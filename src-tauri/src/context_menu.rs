//! Интеграция в контекстное меню Windows (HKCU) и быстрый запуск действий для ярлыков Steam, .lnk, .exe и папок.

use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};
use tauri::{AppHandle, Emitter, Manager};

use crate::{
    hypervisor, luatools,
    optiscaler::{self, OptiConfig, OptiInstallRequest},
    saves, steam_library,
};

#[cfg(target_os = "windows")]
use winreg::{enums::HKEY_CURRENT_USER, RegKey};

const CONTEXT_SUBMENU_KEY: &str = r"Software\Classes\EclipseStudio.ContextMenu";
const CONTEXT_SUBMENU_PROGID: &str = "EclipseStudio.ContextMenu";
#[cfg(target_os = "windows")]
const CONTEXT_CONFIG_KEY: &str = r"Software\EclipseStudio\ContextMenu";
const CTX_DEFAULT_ORDER: &[&str] = &[
    "noFg",
    "withFg",
    "update",
    "uninstall",
    "hvAdd",
    "backupSaves",
    "openGameDir",
];
#[cfg(target_os = "windows")]
const CONTEXT_BACKGROUND_KEY: &str = r"Software\Classes\Directory\Background\shell\EclipseStudio";
#[cfg(target_os = "windows")]
const CONTEXT_HOST_KEYS: &[&str] = &[
    r"Software\Classes\lnkfile\shell\EclipseStudio",
    r"Software\Classes\InternetShortcut\shell\EclipseStudio",
    r"Software\Classes\exefile\shell\EclipseStudio",
    r"Software\Classes\Directory\shell\EclipseStudio",
    CONTEXT_BACKGROUND_KEY,
];

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ContextMenuStatus {
    pub supported: bool,
    pub enabled: bool,
    pub exe_path: Option<String>,
    pub matches_current_exe: bool,
}

/// Полная конфигурация пунктов контекстного меню Проводника Windows
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ContextMenuConfig {
    pub supported: bool,
    pub enabled: bool,
    pub matches_current_exe: bool,
    #[serde(default)]
    pub smart: bool,
    pub no_fg: bool,
    pub with_fg: bool,
    pub update: bool,
    pub uninstall: bool,
    pub hv_add: bool,
    pub backup_saves: bool,
    pub open_game_dir: bool,
    pub order: Vec<String>,
}

/// Входные настройки контекстного меню от UI
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ContextMenuConfigInput {
    pub enabled: bool,
    #[serde(default)]
    pub smart: bool,
    #[serde(default = "default_true")]
    pub no_fg: bool,
    #[serde(default = "default_true")]
    pub with_fg: bool,
    #[serde(default = "default_true")]
    pub update: bool,
    #[serde(default = "default_true")]
    pub uninstall: bool,
    #[serde(default = "default_true")]
    pub hv_add: bool,
    #[serde(default = "default_true")]
    pub backup_saves: bool,
    #[serde(default = "default_true")]
    pub open_game_dir: bool,
    #[serde(default)]
    pub order: Vec<String>,
}

fn default_true() -> bool {
    true
}

impl Default for ContextMenuConfig {
    fn default() -> Self {
        Self {
            supported: cfg!(target_os = "windows"),
            enabled: false,
            matches_current_exe: false,
            smart: false,
            no_fg: true,
            with_fg: true,
            update: true,
            uninstall: true,
            hv_add: true,
            backup_saves: true,
            open_game_dir: true,
            order: CTX_DEFAULT_ORDER.iter().map(|s| (*s).to_string()).collect(),
        }
    }
}

/// Упорядочивает список пунктов меню и дополняет отсутствующими значениями по умолчанию
pub(crate) fn normalize_ctx_order(input: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(CTX_DEFAULT_ORDER.len());
    for item in input {
        if let Some(canonical) = CTX_DEFAULT_ORDER.iter().find(|&&k| k == item.as_str()) {
            if !out.iter().any(|existing| existing == canonical) {
                out.push((*canonical).to_string());
            }
        }
    }
    for &default_item in CTX_DEFAULT_ORDER {
        if !out.iter().any(|existing| existing == default_item) {
            out.push(default_item.to_string());
        }
    }
    out
}

/// Логическая группа пункта меню для вставки разделителей между секциями
pub(crate) fn ctx_action_group(action: &str) -> u8 {
    match action {
        "noFg" | "withFg" => 1,
        "update" | "uninstall" => 2,
        _ => 3,
    }
}

fn ctx_action_to_suffix(action: &str) -> Option<&'static str> {
    match action {
        "noFg" => Some("opti_no_fg"),
        "withFg" => Some("opti_with_fg"),
        "update" => Some("opti_update"),
        "uninstall" => Some("opti_remove"),
        "hvAdd" => Some("hv_add"),
        "backupSaves" => Some("backup_saves"),
        "openGameDir" => Some("open_game_dir"),
        _ => None,
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ContextLaunchPayload {
    pub action: String,
    pub target: String,
    pub title: String,
    pub section_badge: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ContextSummaryItem {
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ContextActionSummary {
    pub title: String,
    pub subtitle: String,
    pub game_dir: String,
    pub items: Vec<ContextSummaryItem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reveal_path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ContextProgressEvent {
    phase: String,
    message: String,
    percent: f64,
}

pub(crate) struct ContextLaunchState {
    pub payload: Option<ContextLaunchPayload>,
    pub started: Mutex<bool>,
}

#[derive(Debug, Clone)]
pub(crate) struct ResolvedContextTarget {
    pub game_name: String,
    pub game_dir: PathBuf,
    pub exe_path: PathBuf,
    pub steam_appid: Option<u64>,
}

fn emit_ctx_progress(app: &AppHandle, phase: &str, message: impl Into<String>, percent: f64) {
    let _ = app.emit(
        "context:progress",
        ContextProgressEvent {
            phase: phase.to_string(),
            message: message.into(),
            percent: percent.clamp(0.0, 100.0),
        },
    );
}

fn action_meta(action: &str) -> Option<(&'static str, &'static str)> {
    match action {
        "opti-no-fg" | "opti-no-fg-dxgi" => Some(("Установка профиля «БЕЗ FG»…", "OptiScaler")),
        "opti-with-fg" | "opti-with-fg-dxgi" => Some(("Установка профиля «С FG»…", "OptiScaler")),
        "opti-no-fg-winmm" => Some(("Установка профиля «БЕЗ FG» (Vulkan)…", "OptiScaler")),
        "opti-with-fg-winmm" => Some(("Установка профиля «С FG» (Vulkan)…", "OptiScaler")),
        "opti-update" => Some(("Проверка и обновление OptiScaler / FG…", "OptiScaler")),
        "opti-remove" => Some(("Удаление OptiScaler и восстановление…", "OptiScaler")),
        "hv-add" => Some(("Добавление игры в Гипервизор…", "Гипервизор")),
        "backup-saves" => Some(("Создание бэкапа сейвов игры…", "Сохранения")),
        "open-game-dir" => Some(("Открытие папки игры…", "Проводник")),
        _ => None,
    }
}

/// Мгновенная обработка `--context-action open-game-dir` / `--open-game-dir` до запуска WebView2.
/// Возвращает `true`, если Проводник уже запущен и процесс можно сразу завершить.
pub(crate) fn try_handle_instant_cli_action() -> bool {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Мгновенный опрос статуса OptiScaler для плагина библиотеки Steam
    if args.first().map(String::as_str) == Some("--steam-opti-status") {
        if let Some(base) = std::env::var_os("LOCALAPPDATA") {
            optiscaler::init_cache(PathBuf::from(base).join("studio.sparki.desktop"));
        }
        let status = args
            .get(1)
            .and_then(|id| optiscaler::smart_menu::steam_status(id));
        println!("{}", status.unwrap_or("unknown"));
        return true;
    }
    let target_raw = if let Some(idx) = args.iter().position(|a| a == "--open-game-dir") {
        args.get(idx + 1).cloned()
    } else if let Some(idx) = args.iter().position(|a| a == "--context-action") {
        if args.get(idx + 1).map(|s| s.trim()) == Some("open-game-dir") {
            args.get(idx + 2).cloned()
        } else {
            None
        }
    } else {
        None
    };

    let Some(raw) = target_raw else {
        return false;
    };
    let Ok(resolved) = resolve_context_target(&raw) else {
        return false;
    };
    if !resolved.game_dir.is_dir() {
        return false;
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("explorer.exe")
            .arg(&resolved.game_dir)
            .creation_flags(0x08000000)
            .spawn();
        true
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// Разбирает аргументы запуска `--context-action <action> <target>`
pub(crate) fn parse_context_launch_args_from<I>(args: I) -> Option<ContextLaunchPayload>
where
    I: IntoIterator<Item = String>,
{
    let list: Vec<String> = args.into_iter().collect();
    let idx = list.iter().position(|a| a == "--context-action")?;
    let action = list.get(idx + 1)?.trim().to_string();
    let target = list.get(idx + 2)?.trim().trim_matches('"').to_string();
    if action.is_empty() || target.is_empty() {
        return None;
    }
    let (title, section_badge) = action_meta(&action)?;
    Some(ContextLaunchPayload {
        action,
        target,
        title: title.to_string(),
        section_badge: section_badge.to_string(),
    })
}

pub(crate) fn parse_context_launch_args() -> Option<ContextLaunchPayload> {
    parse_context_launch_args_from(std::env::args())
}

fn display_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    if let Some(unc) = text.strip_prefix("\\\\?\\UNC\\") {
        format!("\\\\{unc}")
    } else {
        text.strip_prefix("\\\\?\\").unwrap_or(&text).to_string()
    }
}

/// Извлекает путь к EXE из командной строки вида `"C:\...\app.exe" --context-action ...`
fn extract_exe_from_command(cmd: &str) -> Option<String> {
    let trimmed = cmd.trim();
    if let Some(rest) = trimmed.strip_prefix('"') {
        let end = rest.find('"')?;
        let exe = rest[..end].trim();
        return (!exe.is_empty()).then(|| exe.to_string());
    }
    let first = trimmed.split_whitespace().next()?.trim();
    (!first.is_empty()).then(|| first.to_string())
}

/// Извлекает первый путь к EXE из строки аргументов .lnk (в кавычках или без)
pub(crate) fn extract_exe_from_args(args: &str) -> Option<PathBuf> {
    let trimmed = args.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('"') {
        if let Some(end) = rest.find('"') {
            let candidate = PathBuf::from(rest[..end].trim());
            if candidate
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
                && candidate.is_file()
            {
                return Some(candidate);
            }
        }
    }
    if let Some(exe_pos) = trimmed.to_ascii_lowercase().find(".exe") {
        let raw = trimmed[..exe_pos + 4].trim().trim_matches('"');
        let candidate = PathBuf::from(raw);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Декодирует содержимое Windows .url файла (UTF-8 / UTF-16LE / ANSI)
pub(crate) fn decode_url_file_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) || (bytes.len() >= 4 && bytes[1] == 0 && bytes[3] == 0) {
        let body = bytes.strip_prefix(&[0xFF, 0xFE]).unwrap_or(bytes);
        let u16s: Vec<u16> = body
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.trim_start_matches('\u{feff}').to_string();
    }
    String::from_utf8_lossy(bytes).into_owned()
}

/// Извлекает поля URL и IconFile из INI-подобного .url ярлыка
pub(crate) fn parse_url_shortcut_fields(text: &str) -> (Option<String>, Option<String>) {
    let mut url = None;
    let mut icon_file = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some((k, v)) = trimmed.split_once('=') {
            let key = k.trim();
            let val = v.trim().trim_matches('"');
            if key.eq_ignore_ascii_case("URL") && !val.is_empty() && url.is_none() {
                url = Some(val.to_string());
            } else if key.eq_ignore_ascii_case("IconFile") && !val.is_empty() && icon_file.is_none()
            {
                icon_file = Some(val.to_string());
            }
        }
    }
    (url, icon_file)
}

/// Извлекает Steam AppID из ссылок steam://rungameid/<id>, steam://run/<id>, steam://launch/<id>
pub(crate) fn parse_steam_url_appid(raw_url: &str) -> Option<u64> {
    let lower = raw_url.trim().to_ascii_lowercase();
    let rest = lower.strip_prefix("steam://")?;
    let mut parts = rest.split('/').filter(|s| !s.is_empty());
    let verb = parts.next()?;
    if !matches!(
        verb,
        "rungameid" | "run" | "launch" | "validate" | "install"
    ) {
        return None;
    }
    let id_token = parts.next()?.split(['?', '#']).next()?;
    let digits: String = id_token
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    if digits.is_empty() {
        return None;
    }
    digits.parse::<u64>().ok()
}

#[cfg(target_os = "windows")]
pub(crate) fn read_lnk_target(
    lnk_path: &Path,
) -> Result<(Option<PathBuf>, String, Option<PathBuf>), String> {
    use windows::{
        core::{Interface, PCWSTR},
        Win32::System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
            COINIT_APARTMENTTHREADED, STGM_READ,
        },
        Win32::UI::Shell::{IShellLinkW, ShellLink},
    };

    unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let should_uninit = hr.is_ok();
        let res = (|| -> Result<(Option<PathBuf>, String, Option<PathBuf>), String> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("Не удалось открыть ярлык через Windows COM: {e}"))?;
            let persist: IPersistFile = link
                .cast()
                .map_err(|e| format!("Ошибка чтения файла ярлыка: {e}"))?;
            let mut wide_path: Vec<u16> = lnk_path
                .as_os_str()
                .to_string_lossy()
                .encode_utf16()
                .collect();
            wide_path.push(0);
            persist
                .Load(PCWSTR(wide_path.as_ptr()), STGM_READ)
                .map_err(|e| format!("Не удалось загрузить ярлык .lnk: {e}"))?;

            let mut path_buf = vec![0u16; 4096];
            let target = if link
                .GetPath(&mut path_buf, std::ptr::null_mut(), 4) // SLGP_RAWPATH = 4
                .is_ok()
            {
                let end = path_buf
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(path_buf.len());
                let s = String::from_utf16_lossy(&path_buf[..end])
                    .trim()
                    .to_string();
                (!s.is_empty()).then(|| PathBuf::from(s))
            } else if link.GetPath(&mut path_buf, std::ptr::null_mut(), 0).is_ok() {
                let end = path_buf
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(path_buf.len());
                let s = String::from_utf16_lossy(&path_buf[..end])
                    .trim()
                    .to_string();
                (!s.is_empty()).then(|| PathBuf::from(s))
            } else {
                None
            };

            let mut args_buf = vec![0u16; 4096];
            let args = if link.GetArguments(&mut args_buf).is_ok() {
                let end = args_buf
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(args_buf.len());
                String::from_utf16_lossy(&args_buf[..end])
                    .trim()
                    .to_string()
            } else {
                String::new()
            };

            let mut wd_buf = vec![0u16; 4096];
            let working_dir = if link.GetWorkingDirectory(&mut wd_buf).is_ok() {
                let end = wd_buf.iter().position(|&c| c == 0).unwrap_or(wd_buf.len());
                let s = String::from_utf16_lossy(&wd_buf[..end]).trim().to_string();
                (!s.is_empty()).then(|| PathBuf::from(s))
            } else {
                None
            };

            Ok((target, args, working_dir))
        })();
        if should_uninit {
            CoUninitialize();
        }
        res
    }
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn read_lnk_target(
    _lnk_path: &Path,
) -> Result<(Option<PathBuf>, String, Option<PathBuf>), String> {
    Err("Чтение ярлыков .lnk поддерживается только в Windows".into())
}

/// Разрешает папку игры и целевой EXE для файла .url / .lnk / .exe / папки
pub(crate) fn resolve_context_target(raw_target: &str) -> Result<ResolvedContextTarget, String> {
    if let Some(id) = raw_target.strip_prefix("steam-app:") {
        let dir = optiscaler::steam_opti_dir(id, true)?;
        return resolve_context_target(&dir);
    }
    let target = PathBuf::from(raw_target.trim().trim_matches('"'));
    if !target.exists() {
        return Err(format!("Указанный путь не найден: {}", target.display()));
    }

    let ext = target
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let (inspect_input, preferred_exe, steam_appid, forced_name) = if ext == "url" {
        let bytes =
            std::fs::read(&target).map_err(|e| format!("Не удалось прочитать ярлык .url: {e}"))?;
        let text = decode_url_file_bytes(&bytes);
        let (url_opt, icon_opt) = parse_url_shortcut_fields(&text);
        let url_str = url_opt.ok_or("В ярлыке .url отсутствует поле URL=")?;

        if let Some(appid) = parse_steam_url_appid(&url_str) {
            let steam = luatools::resolve_steam_path(None);
            if let Some(game) = steam_library::find_installed_game_by_appid(steam.as_deref(), appid)
            {
                (
                    PathBuf::from(&game.game_dir),
                    None,
                    Some(appid),
                    Some(game.name),
                )
            } else if appid > u32::MAX as u64 {
                // Non-Steam ярлык в Steam: пробуем определить EXE через IconFile
                let icon_exe = icon_opt.map(PathBuf::from).filter(|p| {
                    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) && p.is_file()
                });
                if let Some(exe) = icon_exe {
                    let root = exe.parent().unwrap_or(&exe).to_path_buf();
                    (root, Some(exe), Some(appid), None)
                } else {
                    return Err(
                        "Ярлык Steam указывает на стороннюю игру (Non-Steam). Запустите меню на самом .exe или папке игры."
                            .into(),
                    );
                }
            } else {
                return Err(format!(
                    "Игра Steam (AppID {appid}) не найдена в установленных библиотеках Steam"
                ));
            }
        } else {
            return Err("Этот .url ярлык не является ярлыком игры Steam".into());
        }
    } else if ext == "lnk" {
        let (lnk_target, args, working_dir) = read_lnk_target(&target)?;
        // Если ярлык указывает на лаунчер Eclipse-HV.exe — берём реальный EXE игры из аргументов
        let is_hv_launcher = lnk_target.as_ref().is_some_and(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("Eclipse-HV.exe"))
        });
        if is_hv_launcher {
            if let Some(arg_exe) = extract_exe_from_args(&args) {
                let root = working_dir
                    .filter(|d| d.is_dir())
                    .or_else(|| arg_exe.parent().map(|p| p.to_path_buf()))
                    .unwrap_or_else(|| arg_exe.clone());
                (root, Some(arg_exe), None, None)
            } else if let Some(wd) = working_dir.filter(|d| d.is_dir()) {
                (wd, None, None, None)
            } else {
                return Err("Не удалось определить EXE игры из ярлыка Eclipse-HV".into());
            }
        } else if let Some(t) = lnk_target {
            if t.is_dir() {
                (t, None, None, None)
            } else if t.is_file() {
                let is_exe = t.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"));
                if is_exe {
                    // Если аргумент содержит другой игровой EXE — учитываем, иначе проверяем папку (UE Win64 vs прямой EXE)
                    let arg_exe = extract_exe_from_args(&args);
                    let parent = t.parent().unwrap_or(&t).to_path_buf();
                    let size = std::fs::metadata(&t).map(|m| m.len()).unwrap_or(0);
                    let has_ue_subdir = parent.join("Engine").is_dir()
                        || parent
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .is_some_and(|stem| {
                                parent.join(stem).join("Binaries").join("Win64").is_dir()
                            });
                    let chosen_pref = if arg_exe.is_some() {
                        arg_exe
                    } else if size < 12 * 1024 * 1024 && has_ue_subdir {
                        // Корневой загрузчик Unreal Engine -> даём инспектору выбрать Binaries\Win64\*-Shipping.exe
                        None
                    } else {
                        Some(t.clone())
                    };
                    (parent, chosen_pref, None, None)
                } else if let Some(wd) = working_dir.filter(|d| d.is_dir()) {
                    (wd, None, None, None)
                } else {
                    return Err("Ярлык .lnk не указывает на исполняемый файл или папку игры".into());
                }
            } else if let Some(wd) = working_dir.filter(|d| d.is_dir()) {
                (wd, None, None, None)
            } else {
                return Err(format!("Цель ярлыка не найдена: {}", t.display()));
            }
        } else if let Some(wd) = working_dir.filter(|d| d.is_dir()) {
            (wd, None, None, None)
        } else {
            return Err("Не удалось прочитать путь цели из ярлыка .lnk".into());
        }
    } else if target.is_dir() {
        (target, None, None, None)
    } else if target.is_file() && ext == "exe" {
        let parent = target.parent().unwrap_or(&target).to_path_buf();
        (parent, Some(target), None, None)
    } else {
        return Err("Поддерживаются ярлыки (.url / .lnk), EXE-файлы и папки с игрой".into());
    };

    let inspected = optiscaler::inspect_game_with_exe_impl(
        &display_path(&inspect_input),
        preferred_exe.as_deref().and_then(|p| p.to_str()),
    )?;
    let selected_exe_str = inspected
        .selected_exe
        .or_else(|| inspected.exes.first().map(|e| e.path.clone()))
        .ok_or("В папке игры не найден исполняемый файл (.exe)")?;
    let exe_path = PathBuf::from(&selected_exe_str);
    let game_dir = exe_path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from(&inspected.game_dir));

    Ok(ResolvedContextTarget {
        game_name: forced_name.unwrap_or(inspected.game_name),
        game_dir,
        exe_path,
        steam_appid,
    })
}

fn build_opti_profile_config(existing: &OptiConfig, with_fg: bool) -> OptiConfig {
    let mut cfg = existing.clone();
    cfg.fg_enabled = "true".to_string();
    cfg.fg_input = if with_fg { "nvngxfg" } else { "upscaler" }.to_string();
    cfg.fg_output = if with_fg { "auto" } else { "dlssg" }.to_string();
    cfg.fg_nvgx = "MFGUnlocker".to_string();
    cfg.load_asi_plugins = true;
    cfg
}

fn run_context_action_impl(
    app: &AppHandle,
    payload: &ContextLaunchPayload,
) -> Result<ContextActionSummary, String> {
    let base_dir = app
        .path()
        .app_local_data_dir()
        .map_err(|e| format!("Не удалось определить папку данных приложения: {e}"))?;

    emit_ctx_progress(app, "resolve", "Поиск папки игры…", 6.0);
    let resolved = resolve_context_target(&payload.target)?;
    let exe_str = display_path(&resolved.exe_path);
    let dir_str = display_path(&resolved.game_dir);

    match payload.action.as_str() {
        "opti-scene-feed" => {
            let current = optiscaler::inspect_game_with_exe_impl(&dir_str, Some(&exe_str))?;
            let proxy = if current.is_vulkan {
                "winmm.dll"
            } else {
                "dxgi.dll"
            };
            let res = optiscaler::install_scene_feed_quick(&base_dir, &current, proxy, Some(app))?;
            Ok(ContextActionSummary {
                title: res.title,
                subtitle: res.subtitle,
                game_dir: dir_str,
                items: res
                    .rows
                    .into_iter()
                    .map(|r| ContextSummaryItem {
                        label: r.label,
                        value: r.value,
                    })
                    .collect(),
                reveal_path: None,
            })
        }
        "opti-no-fg" | "opti-with-fg" | "opti-no-fg-dxgi" | "opti-with-fg-dxgi"
        | "opti-no-fg-winmm" | "opti-with-fg-winmm" => {
            let with_fg = payload.action.starts_with("opti-with-fg");
            let current = optiscaler::inspect_game_with_exe_impl(&dir_str, Some(&exe_str))?;
            // Автовыбор proxy: winmm.dll для Vulkan или dxgi.dll по умолчанию
            let proxy = if payload.action.ends_with("winmm") {
                "winmm.dll"
            } else if payload.action.ends_with("dxgi") {
                "dxgi.dll"
            } else if current.is_vulkan {
                "winmm.dll"
            } else {
                "dxgi.dll"
            };
            emit_ctx_progress(
                app,
                "inspect",
                "Проверка встроенных апскейлеров (DLSS / FSR / XeSS)…",
                12.0,
            );
            let detected_upscalers =
                optiscaler::detect_upscalers_deep(&resolved.game_dir, &resolved.exe_path);
            let is_unity = current.engine == "Unity";
            if !is_unity && !current.installed && detected_upscalers.is_empty() {
                return Err(
                    "В этой игре не найдено ни одного встроенного апскейлера (DLSS, FSR или XeSS — проверены все DLL и исполняемый файл). Попробуйте профиль Scene Feed для игр без апскейлера."
                        .into(),
                );
            }
            let config = build_opti_profile_config(&current.config, with_fg);

            emit_ctx_progress(
                app,
                "releases",
                "Поиск последнего Nightly-релиза OptiScaler…",
                16.0,
            );
            let rel_resp = optiscaler::load_releases_impl(&base_dir, "nightly", false);
            let latest_opti = rel_resp.releases.into_iter().next().ok_or_else(|| {
                rel_resp.error.unwrap_or_else(|| {
                    "Не удалось получить список Nightly-релизов OptiScaler".into()
                })
            })?;

            emit_ctx_progress(
                app,
                "opti",
                format!("Установка OptiScaler {} ({proxy})…", latest_opti.tag),
                32.0,
            );
            let req = OptiInstallRequest {
                exe_path: exe_str.clone(),
                channel: "nightly".to_string(),
                version: latest_opti.tag.clone(),
                asset_name: Some(latest_opti.asset_name),
                download_url: Some(latest_opti.download_url),
                local_archive_path: None,
                proxy_dll: proxy.to_string(),
                digest: latest_opti.digest.clone(),
                unity_bridge_version: None,
                unity_mfg_version: None,
                unity_xefg_version: None,
                config: config.clone(),
            };
            optiscaler::install_optiscaler_impl(&base_dir, &req, Some(app))?;
            if is_unity {
                emit_ctx_progress(app, "done", "Комплект Unity установлен", 100.0);
                return Ok(ContextActionSummary {
                    title: format!("OptiScaler {} · Unity", latest_opti.tag),
                    subtitle: "UnityUpscalerBridge + MFGUnlocker + dlssg-to-xefg".to_string(),
                    game_dir: dir_str,
                    items: vec![ContextSummaryItem {
                        label: "OptiScaler".to_string(),
                        value: format!("{} ({proxy})", latest_opti.tag),
                    }],
                    reveal_path: None,
                });
            }

            emit_ctx_progress(app, "mfg", "Установка MFG Unlocker…", 64.0);
            let mfg_rel = optiscaler::load_mfg_releases_impl(&base_dir, false)
                .releases
                .into_iter()
                .next();
            let mfg_tag = mfg_rel
                .as_ref()
                .map(|r| r.tag.clone())
                .unwrap_or_else(|| "latest".into());
            optiscaler::install_mfg_unlocker_impl(
                &base_dir,
                &exe_str,
                mfg_rel.as_ref().map(|r| r.tag.clone()),
                mfg_rel.as_ref().map(|r| r.asset_name.clone()),
                mfg_rel.as_ref().map(|r| r.download_url.clone()),
                mfg_rel.as_ref().and_then(|r| r.digest.as_deref()),
                Some(app),
            )?;

            emit_ctx_progress(app, "xefg", "Установка dlssg-to-xefg…", 82.0);
            let xefg_rel = optiscaler::load_xefg_releases_impl(&base_dir, false, None)
                .releases
                .into_iter()
                .next();
            let xefg_tag = xefg_rel
                .as_ref()
                .map(|r| r.tag.clone())
                .unwrap_or_else(|| "latest".into());
            let xefg_digest = xefg_rel.as_ref().and_then(|r| r.digest.clone());
            optiscaler::install_xefg_impl(
                &base_dir,
                &exe_str,
                xefg_rel.as_ref().map(|r| r.tag.clone()),
                xefg_rel.as_ref().map(|r| r.asset_name.clone()),
                xefg_rel.as_ref().map(|r| r.download_url.clone()),
                None,
                xefg_digest.as_deref(),
                Some(app),
            )?;

            emit_ctx_progress(app, "done", "Завершение настройки OptiScaler.ini…", 100.0);
            let profile_name = if with_fg {
                "«С FG»"
            } else {
                "«БЕЗ FG»"
            };
            let mut items = vec![ContextSummaryItem {
                label: "OptiScaler".to_string(),
                value: format!("{} ({proxy})", latest_opti.tag),
            }];

            if current.engine == "Unity" {
                emit_ctx_progress(app, "done", "Комплект Unity обновлён", 100.0);
                return Ok(ContextActionSummary {
                    title: format!("OptiScaler {} · Unity", latest_opti.tag),
                    subtitle: "UnityUpscalerBridge + MFGUnlocker + dlssg-to-xefg".to_string(),
                    game_dir: dir_str,
                    items,
                    reveal_path: None,
                });
            }
            if !detected_upscalers.is_empty() {
                items.push(ContextSummaryItem {
                    label: "Апскейлеры".to_string(),
                    value: detected_upscalers.join(", "),
                });
            }
            items.push(ContextSummaryItem {
                label: "MFG Unlocker".to_string(),
                value: mfg_tag,
            });
            items.push(ContextSummaryItem {
                label: "dlssg-to-xefg".to_string(),
                value: xefg_tag,
            });
            Ok(ContextActionSummary {
                title: format!("Профиль {profile_name} установлен"),
                subtitle: "Все последние компоненты загружены и настроены.".to_string(),
                game_dir: dir_str,
                items,
                reveal_path: None,
            })
        }
        "opti-update" => {
            let current = optiscaler::inspect_game_with_exe_impl(&dir_str, Some(&exe_str))?;
            if current.installed_channel.as_deref() == Some("scene-feed") {
                let res = optiscaler::update_scene_feed_quick(&base_dir, &current, Some(app))?;
                return Ok(ContextActionSummary {
                    title: res.title,
                    subtitle: res.subtitle,
                    game_dir: dir_str,
                    items: res
                        .rows
                        .into_iter()
                        .map(|r| ContextSummaryItem {
                            label: r.label,
                            value: r.value,
                        })
                        .collect(),
                    reveal_path: None,
                });
            }
            if !current.installed {
                return Err("OptiScaler в этой папке не установлен. Сначала выберите профиль «БЕЗ FG» или «С FG».".into());
            }
            let channel = match current.installed_channel.as_deref() {
                Some("stable") => "stable",
                _ => "nightly",
            };
            let proxy = current.installed_proxy.clone().unwrap_or_else(|| {
                if current.is_vulkan {
                    "winmm.dll".to_string()
                } else {
                    "dxgi.dll".to_string()
                }
            });

            emit_ctx_progress(
                app,
                "releases",
                "Проверка последней версии OptiScaler…",
                18.0,
            );
            let rel_resp = optiscaler::load_releases_impl(&base_dir, channel, true);
            let latest_opti = rel_resp.releases.into_iter().next().ok_or_else(|| {
                rel_resp
                    .error
                    .unwrap_or_else(|| "Не удалось получить релизы OptiScaler с GitHub".into())
            })?;

            let req = OptiInstallRequest {
                exe_path: exe_str.clone(),
                channel: channel.to_string(),
                version: latest_opti.tag.clone(),
                asset_name: Some(latest_opti.asset_name),
                download_url: Some(latest_opti.download_url),
                local_archive_path: None,
                proxy_dll: proxy.clone(),
                digest: latest_opti.digest.clone(),
                unity_bridge_version: None,
                unity_mfg_version: None,
                unity_xefg_version: None,
                config: current.config.clone(),
            };
            optiscaler::install_optiscaler_impl(&base_dir, &req, Some(app))?;

            let mut items = vec![ContextSummaryItem {
                label: "OptiScaler".to_string(),
                value: format!("{} ({proxy})", latest_opti.tag),
            }];

            if current.engine == "Unity" {
                emit_ctx_progress(app, "done", "Комплект Unity обновлён", 100.0);
                return Ok(ContextActionSummary {
                    title: format!("OptiScaler {} · Unity", latest_opti.tag),
                    subtitle: "UnityUpscalerBridge + MFGUnlocker + dlssg-to-xefg".to_string(),
                    game_dir: dir_str,
                    items,
                    reveal_path: None,
                });
            }

            if current.mfg_unlocker_installed {
                emit_ctx_progress(app, "mfg", "Обновление MFG Unlocker…", 65.0);
                let mfg_rel = optiscaler::load_mfg_releases_impl(&base_dir, true)
                    .releases
                    .into_iter()
                    .next();
                let mfg_tag = mfg_rel
                    .as_ref()
                    .map(|r| r.tag.clone())
                    .unwrap_or_else(|| "latest".into());
                optiscaler::install_mfg_unlocker_impl(
                    &base_dir,
                    &exe_str,
                    mfg_rel.as_ref().map(|r| r.tag.clone()),
                    mfg_rel.as_ref().map(|r| r.asset_name.clone()),
                    mfg_rel.as_ref().map(|r| r.download_url.clone()),
                    mfg_rel.as_ref().and_then(|r| r.digest.as_deref()),
                    Some(app),
                )?;
                items.push(ContextSummaryItem {
                    label: "MFG Unlocker".to_string(),
                    value: mfg_tag,
                });
            }

            if current.xefg_installed {
                emit_ctx_progress(app, "xefg", "Обновление dlssg-to-xefg…", 84.0);
                let xefg_rel = optiscaler::load_xefg_releases_impl(&base_dir, true, None)
                    .releases
                    .into_iter()
                    .next();
                let xefg_tag = xefg_rel
                    .as_ref()
                    .map(|r| r.tag.clone())
                    .unwrap_or_else(|| "latest".into());
                let xefg_digest = xefg_rel.as_ref().and_then(|r| r.digest.clone());
                optiscaler::install_xefg_impl(
                    &base_dir,
                    &exe_str,
                    xefg_rel.as_ref().map(|r| r.tag.clone()),
                    xefg_rel.as_ref().map(|r| r.asset_name.clone()),
                    xefg_rel.as_ref().map(|r| r.download_url.clone()),
                    None,
                    xefg_digest.as_deref(),
                    Some(app),
                )?;
                items.push(ContextSummaryItem {
                    label: "dlssg-to-xefg".to_string(),
                    value: xefg_tag,
                });
            }

            emit_ctx_progress(app, "done", "Обновление завершено", 100.0);
            Ok(ContextActionSummary {
                title: "OptiScaler обновлён".to_string(),
                subtitle: "Актуальные компоненты установлены с сохранением ваших настроек."
                    .to_string(),
                game_dir: dir_str,
                items,
                reveal_path: None,
            })
        }
        "opti-remove" => {
            emit_ctx_progress(app, "remove", "Удаление модулей FG и OptiScaler…", 45.0);
            let _ = optiscaler::uninstall_fg_modules_impl(&exe_str);
            let unres = optiscaler::uninstall_optiscaler_impl(&exe_str)?;
            emit_ctx_progress(app, "done", "Очистка завершена", 100.0);
            Ok(ContextActionSummary {
                title: "OptiScaler удалён".to_string(),
                subtitle: unres.message,
                game_dir: dir_str,
                items: vec![ContextSummaryItem {
                    label: "Игра".to_string(),
                    value: resolved.game_name,
                }],
                reveal_path: None,
            })
        }
        "hv-add" => {
            emit_ctx_progress(app, "hv", "Добавление игры и подготовка Eclipse-HV…", 55.0);
            hypervisor::add_game_inner(app.clone(), exe_str.clone(), Some(false), None)?;
            emit_ctx_progress(app, "done", "Готово", 100.0);
            let mut items = vec![
                ContextSummaryItem {
                    label: "Игра".to_string(),
                    value: resolved.game_name,
                },
                ContextSummaryItem {
                    label: "Исполняемый файл".to_string(),
                    value: resolved
                        .exe_path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("Game.exe")
                        .to_string(),
                },
            ];
            if let Some(appid) = resolved.steam_appid {
                items.push(ContextSummaryItem {
                    label: "Steam AppID".to_string(),
                    value: appid.to_string(),
                });
            }
            Ok(ContextActionSummary {
                title: "Игра добавлена в Гипервизор".to_string(),
                subtitle: "Eclipse-HV.exe скопирован в папку игры, профиль сохранён.".to_string(),
                game_dir: dir_str,
                items,
                reveal_path: None,
            })
        }
        "backup-saves" => {
            emit_ctx_progress(
                app,
                "backup",
                format!("Поиск и архивация сохранений «{}»…", resolved.game_name),
                45.0,
            );
            let summary = saves::backup_game_saves(
                &resolved.game_name,
                resolved.steam_appid,
                Some(&resolved.game_dir),
            )?;
            emit_ctx_progress(app, "done", "Бэкап сохранений создан", 100.0);
            let archive_name = Path::new(&summary.archive_path)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("backup.zip")
                .to_string();
            let size_text = if summary.archive_bytes >= 1024 * 1024 {
                format!("{:.2} МБ", summary.archive_bytes as f64 / (1024.0 * 1024.0))
            } else if summary.archive_bytes >= 1024 {
                format!("{} КБ", (summary.archive_bytes / 1024).max(1))
            } else {
                format!("{} Б", summary.archive_bytes)
            };
            Ok(ContextActionSummary {
                title: "Бэкап сейвов создан".to_string(),
                subtitle: "Архив можно восстановить в 1 клик во вкладке «Сохранения» (хранится до 5 копий)."
                    .to_string(),
                game_dir: summary.backup_dir,
                reveal_path: Some(summary.archive_path.clone()),
                items: vec![
                    ContextSummaryItem {
                        label: "Игра".to_string(),
                        value: summary.game_name,
                    },
                    ContextSummaryItem {
                        label: "Сохранения".to_string(),
                        value: format!(
                            "{} папк. · {} файл. ({size_text})",
                            summary.folder_count, summary.file_count
                        ),
                    },
                    ContextSummaryItem {
                        label: "Архив".to_string(),
                        value: archive_name,
                    },
                ],
            })
        }
        "open-game-dir" => {
            emit_ctx_progress(app, "open", "Открытие папки игры…", 70.0);
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                std::process::Command::new("explorer.exe")
                    .arg(&resolved.game_dir)
                    .creation_flags(0x08000000)
                    .spawn()
                    .map_err(|e| format!("Не удалось открыть Проводник Windows: {e}"))?;
            }
            emit_ctx_progress(app, "done", "Готово", 100.0);
            Ok(ContextActionSummary {
                title: "Папка игры открыта".to_string(),
                subtitle: "Расположение открыто в Проводнике Windows.".to_string(),
                game_dir: dir_str,
                items: vec![ContextSummaryItem {
                    label: "Игра".to_string(),
                    value: resolved.game_name,
                }],
                reveal_path: None,
            })
        }
        _ => Err(format!(
            "Неизвестное действие контекстного меню: {}",
            payload.action
        )),
    }
}

#[cfg(target_os = "windows")]
#[derive(Clone)]
struct RegValueSnapshot {
    bytes: Vec<u8>,
    vtype: winreg::enums::RegType,
}

#[cfg(target_os = "windows")]
#[derive(Clone)]
struct RegKeySnapshot {
    path: String,
    values: Vec<(String, RegValueSnapshot)>,
    subkeys: Vec<RegKeySnapshot>,
}

#[cfg(target_os = "windows")]
struct RegistryBackup {
    path: String,
    snapshot: Option<RegKeySnapshot>,
}

#[cfg(target_os = "windows")]
fn snapshot_registry_key(hkcu: &RegKey, path: &str) -> Option<RegKeySnapshot> {
    let key = hkcu.open_subkey(path).ok()?;
    let mut values = Vec::new();
    for name in key.enum_values().flatten() {
        if let Ok(value) = key.get_raw_value(&name.0) {
            values.push((
                name.0,
                RegValueSnapshot {
                    bytes: value.bytes,
                    vtype: value.vtype,
                },
            ));
        }
    }
    let mut subkeys = Vec::new();
    for name in key.enum_keys().flatten() {
        let child = format!(r"{path}\{name}");
        if let Some(snapshot) = snapshot_registry_key(hkcu, &child) {
            subkeys.push(snapshot);
        }
    }
    Some(RegKeySnapshot {
        path: path.to_string(),
        values,
        subkeys,
    })
}

#[cfg(target_os = "windows")]
fn restore_registry_key(hkcu: &RegKey, snapshot: &RegKeySnapshot) -> Result<(), String> {
    let (key, _) = hkcu.create_subkey(&snapshot.path).map_err(|e| {
        format!(
            "Не удалось восстановить ключ реестра {}: {e}",
            snapshot.path
        )
    })?;
    for (name, value) in &snapshot.values {
        let raw = winreg::RegValue {
            bytes: value.bytes.clone(),
            vtype: value.vtype.clone(),
        };
        key.set_raw_value(name, &raw)
            .map_err(|e| format!("Не удалось восстановить значение {name}: {e}"))?;
    }
    for subkey in &snapshot.subkeys {
        restore_registry_key(hkcu, subkey)?;
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn backup_registry_paths(hkcu: &RegKey, paths: &[&str]) -> Vec<RegistryBackup> {
    paths
        .iter()
        .map(|path| RegistryBackup {
            path: (*path).to_string(),
            snapshot: snapshot_registry_key(hkcu, path),
        })
        .collect()
}

#[cfg(target_os = "windows")]
fn restore_registry_backups(hkcu: &RegKey, backups: &[RegistryBackup]) -> Result<(), String> {
    let mut errors = Vec::new();
    for backup in backups {
        let _ = hkcu.delete_subkey_all(&backup.path);
        if let Some(snapshot) = &backup.snapshot {
            if let Err(error) = restore_registry_key(hkcu, snapshot) {
                errors.push(error);
            }
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

#[cfg(target_os = "windows")]
fn context_registry_paths() -> Vec<&'static str> {
    let mut paths = vec![CONTEXT_SUBMENU_KEY];
    paths.extend(CONTEXT_HOST_KEYS.iter().copied());
    paths
}

#[cfg(target_os = "windows")]
fn notify_shell_associations() {
    use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
}

#[cfg(target_os = "windows")]
fn read_saved_ctx_config() -> ContextMenuConfig {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let mut cfg = ContextMenuConfig::default();
    if let Ok(key) = hkcu.open_subkey(CONTEXT_CONFIG_KEY) {
        if let Ok(raw) = key.get_value::<String, _>("Json") {
            if let Ok(parsed) = serde_json::from_str::<ContextMenuConfigInput>(&raw) {
                cfg.smart = parsed.smart;
                cfg.no_fg = parsed.no_fg;
                cfg.with_fg = parsed.with_fg;
                cfg.update = parsed.update;
                cfg.uninstall = parsed.uninstall;
                cfg.hv_add = parsed.hv_add;
                cfg.backup_saves = parsed.backup_saves;
                cfg.open_game_dir = parsed.open_game_dir;
                cfg.order = normalize_ctx_order(&parsed.order);
            }
        }
    }
    let st = read_context_menu_status_impl();
    cfg.supported = st.supported;
    cfg.enabled = st.enabled;
    cfg.matches_current_exe = st.matches_current_exe;
    cfg
}

#[cfg(not(target_os = "windows"))]
fn read_saved_ctx_config() -> ContextMenuConfig {
    ContextMenuConfig::default()
}

#[cfg(target_os = "windows")]
fn save_ctx_config_state(cfg: &ContextMenuConfig) -> Result<(), String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let backup = backup_registry_paths(&hkcu, &[CONTEXT_CONFIG_KEY]);
    let result = (|| -> Result<(), String> {
        let (key, _) = hkcu
            .create_subkey(CONTEXT_CONFIG_KEY)
            .map_err(|e| format!("Не удалось сохранить параметры контекстного меню: {e}"))?;
        let json = serde_json::to_string(cfg).map_err(|e| e.to_string())?;
        key.set_value("Json", &json)
            .map_err(|e| format!("Не удалось записать конфигурацию контекстного меню: {e}"))?;
        Ok(())
    })();
    if let Err(error) = result {
        let restore = restore_registry_backups(&hkcu, &backup);
        return Err(match restore {
            Ok(()) => error,
            Err(restore_error) => {
                format!("{error}. Не удалось восстановить конфигурацию: {restore_error}")
            }
        });
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn read_context_menu_status_impl() -> ContextMenuStatus {
    let current_exe = std::env::current_exe().ok().map(|p| display_path(&p));
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let shell_path = format!(r"{CONTEXT_SUBMENU_KEY}\shell");
    let mut registered_exe = hkcu.open_subkey(&shell_path).ok().and_then(|shell_key| {
        shell_key
            .enum_keys()
            .filter_map(Result::ok)
            .find_map(|sub| {
                shell_key
                    .open_subkey(format!(r"{sub}\command"))
                    .ok()
                    .and_then(|k| k.get_value::<String, _>("").ok())
                    .and_then(|cmd| extract_exe_from_command(&cmd))
            })
    });
    if registered_exe.is_none() {
        // В режиме умного меню команда хранится прямо в ключе хоста
        registered_exe = CONTEXT_HOST_KEYS.iter().find_map(|host| {
            hkcu.open_subkey(format!(r"{host}\command"))
                .ok()
                .and_then(|k| k.get_value::<String, _>("").ok())
                .and_then(|cmd| extract_exe_from_command(&cmd))
        });
    }
    let host_exists = CONTEXT_HOST_KEYS
        .iter()
        .all(|path| hkcu.open_subkey(path).is_ok());
    let enabled = registered_exe.is_some() && host_exists;
    let matches_current_exe = match (&registered_exe, &current_exe) {
        (Some(reg), Some(cur)) => reg.eq_ignore_ascii_case(cur),
        _ => false,
    };
    ContextMenuStatus {
        supported: true,
        enabled,
        exe_path: registered_exe,
        matches_current_exe,
    }
}

#[cfg(not(target_os = "windows"))]
fn read_context_menu_status_impl() -> ContextMenuStatus {
    ContextMenuStatus {
        supported: false,
        enabled: false,
        exe_path: None,
        matches_current_exe: false,
    }
}

#[cfg(target_os = "windows")]
fn write_context_menu_registry_with_config(
    cfg: &ContextMenuConfig,
) -> Result<ContextMenuStatus, String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let backup = backup_registry_paths(&hkcu, &context_registry_paths());
    match write_context_menu_registry_with_config_inner(cfg) {
        Ok(status) => Ok(status),
        Err(error) => {
            let restore = restore_registry_backups(&hkcu, &backup);
            Err(match restore {
                Ok(()) => error,
                Err(restore_error) => {
                    format!("{error}. Не удалось восстановить прежнее меню: {restore_error}")
                }
            })
        }
    }
}

#[cfg(target_os = "windows")]
fn write_context_menu_registry_with_config_inner(
    cfg: &ContextMenuConfig,
) -> Result<ContextMenuStatus, String> {
    let current_exe = std::env::current_exe()
        .map_err(|e| format!("Не удалось определить путь к EXE приложения: {e}"))?;
    let exe_str = display_path(&current_exe);
    let icon_val = format!("\"{exe_str}\",0");
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);

    if cfg.smart {
        let _ = hkcu.delete_subkey_all(CONTEXT_SUBMENU_KEY);
        for host in CONTEXT_HOST_KEYS {
            let arg = if *host == CONTEXT_BACKGROUND_KEY {
                "%V"
            } else {
                "%1"
            };
            let (host_key, _) = hkcu
                .create_subkey(host)
                .map_err(|e| format!("Не удалось зарегистрировать умное меню ({host}): {e}"))?;
            let _ = host_key.delete_subkey_all("command");
            let _ = host_key.delete_value("ExtendedSubCommandsKey");
            let _ = host_key.delete_value("SubCommands");
            host_key
                .set_value("MUIVerb", &"Eclipse Studio")
                .map_err(|e| format!("Ошибка записи заголовка меню ({host}): {e}"))?;
            host_key
                .set_value("Icon", &icon_val)
                .map_err(|e| format!("Ошибка записи значка меню ({host}): {e}"))?;
            host_key
                .set_value("MultiSelectModel", &"Single")
                .map_err(|e| format!("Ошибка записи MultiSelectModel ({host}): {e}"))?;
            let (cmd_key, _) = host_key
                .create_subkey("command")
                .map_err(|e| format!("Ошибка создания команды меню ({host}): {e}"))?;
            cmd_key
                .set_value("", &format!("\"{exe_str}\" --smart-menu \"{arg}\""))
                .map_err(|e| format!("Ошибка записи команды меню ({host}): {e}"))?;
        }
        notify_shell_associations();
        return Ok(read_context_menu_status_impl());
    }

    let order = normalize_ctx_order(&cfg.order);
    let mut items: Vec<(String, &str, &str, bool)> = Vec::new();
    let mut prev_group: Option<u8> = None;

    for action in &order {
        let (item_enabled, label, cli_action) = match action.as_str() {
            "noFg" => (cfg.no_fg, "OptiScaler: БЕЗ FG", "opti-no-fg"),
            "withFg" => (cfg.with_fg, "OptiScaler: С FG", "opti-with-fg"),
            "update" => (
                cfg.update,
                "Проверить и обновить OptiScaler / FG",
                "opti-update",
            ),
            "uninstall" => (
                cfg.uninstall,
                "Удалить OptiScaler и восстановить файлы",
                "opti-remove",
            ),
            "hvAdd" => (cfg.hv_add, "Добавить в Гипервизор (Eclipse-HV)", "hv-add"),
            "backupSaves" => (cfg.backup_saves, "Бэкап сейвов игры", "backup-saves"),
            "openGameDir" => (cfg.open_game_dir, "Открыть папку игры", "open-game-dir"),
            _ => continue,
        };
        if !item_enabled {
            continue;
        }
        let Some(suffix) = ctx_action_to_suffix(action) else {
            continue;
        };
        let group = ctx_action_group(action);
        let sep_before = prev_group.is_some_and(|g| g != group);
        prev_group = Some(group);
        let idx = items.len() + 1;
        items.push((format!("{idx:02}_{suffix}"), label, cli_action, sep_before));
    }

    if items.is_empty() {
        return remove_context_menu_registry_inner();
    }

    let _ = hkcu.delete_subkey_all(CONTEXT_SUBMENU_KEY);
    let (submenu_root, _) = hkcu
        .create_subkey(CONTEXT_SUBMENU_KEY)
        .map_err(|e| format!("Не удалось создать ветку контекстного меню в реестре: {e}"))?;
    let (shell_root, _) = submenu_root
        .create_subkey("shell")
        .map_err(|e| format!("Не удалось создать shell-ветку подменю: {e}"))?;

    for (key_name, label, action, sep_before) in &items {
        let (item_key, _) = shell_root
            .create_subkey(key_name)
            .map_err(|e| format!("Ошибка записи пункта {key_name}: {e}"))?;
        item_key
            .set_value("MUIVerb", label)
            .map_err(|e| format!("Ошибка записи MUIVerb для {key_name}: {e}"))?;
        item_key
            .set_value("Icon", &icon_val)
            .map_err(|e| format!("Ошибка записи Icon для {key_name}: {e}"))?;
        if *sep_before {
            item_key
                .set_value("CommandFlags", &0x20u32)
                .map_err(|e| format!("Ошибка записи CommandFlags для {key_name}: {e}"))?;
        }
        let (cmd_key, _) = item_key
            .create_subkey("command")
            .map_err(|e| format!("Ошибка создания command для {key_name}: {e}"))?;
        let cmd_str = format!("\"{exe_str}\" --context-action {action} \"%1\"");
        cmd_key
            .set_value("", &cmd_str)
            .map_err(|e| format!("Ошибка записи команды для {key_name}: {e}"))?;
    }

    for host in CONTEXT_HOST_KEYS {
        let (host_key, _) = hkcu
            .create_subkey(host)
            .map_err(|e| format!("Не удалось зарегистрировать контекстное меню ({host}): {e}"))?;
        let _ = host_key.delete_subkey_all("command");
        let _ = host_key.delete_value("SubCommands");
        let _ = host_key.delete_value("MultiSelectModel");
        host_key
            .set_value("MUIVerb", &"Eclipse Studio")
            .map_err(|e| format!("Ошибка записи заголовка меню ({host}): {e}"))?;
        host_key
            .set_value("Icon", &icon_val)
            .map_err(|e| format!("Ошибка записи значка меню ({host}): {e}"))?;
        host_key
            .set_value("ExtendedSubCommandsKey", &CONTEXT_SUBMENU_PROGID)
            .map_err(|e| format!("Ошибка привязки подменю ({host}): {e}"))?;
    }

    notify_shell_associations();
    Ok(read_context_menu_status_impl())
}

#[cfg(not(target_os = "windows"))]
fn write_context_menu_registry_with_config(
    _cfg: &ContextMenuConfig,
) -> Result<ContextMenuStatus, String> {
    Err("Контекстное меню поддерживается только на Windows".into())
}

#[cfg(target_os = "windows")]
fn write_context_menu_registry() -> Result<ContextMenuStatus, String> {
    let cfg = read_saved_ctx_config();
    write_context_menu_registry_with_config(&cfg)
}

#[cfg(target_os = "windows")]
fn remove_context_menu_registry() -> Result<ContextMenuStatus, String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let backup = backup_registry_paths(&hkcu, &context_registry_paths());
    match remove_context_menu_registry_inner() {
        Ok(status) => Ok(status),
        Err(error) => {
            let restore = restore_registry_backups(&hkcu, &backup);
            Err(match restore {
                Ok(()) => error,
                Err(restore_error) => {
                    format!("{error}. Не удалось восстановить прежнее меню: {restore_error}")
                }
            })
        }
    }
}

#[cfg(target_os = "windows")]
fn remove_context_menu_registry_inner() -> Result<ContextMenuStatus, String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    for host in CONTEXT_HOST_KEYS {
        let _ = hkcu.delete_subkey_all(host);
    }
    let _ = hkcu.delete_subkey_all(CONTEXT_SUBMENU_KEY);
    notify_shell_associations();
    Ok(read_context_menu_status_impl())
}

#[cfg(not(target_os = "windows"))]
fn write_context_menu_registry() -> Result<ContextMenuStatus, String> {
    Err("Контекстное меню поддерживается только на Windows".into())
}

#[cfg(not(target_os = "windows"))]
fn remove_context_menu_registry() -> Result<ContextMenuStatus, String> {
    Ok(read_context_menu_status_impl())
}

/// При обычном старте тихо обновляет путь к текущему EXE, если интеграция уже была включена пользователем
pub(crate) fn refresh_registered_exe_if_enabled() {
    #[cfg(target_os = "windows")]
    {
        let status = read_context_menu_status_impl();
        if status.enabled && !status.matches_current_exe {
            let _ = write_context_menu_registry();
        }
    }
}

#[tauri::command]
pub(crate) async fn context_menu_status() -> ContextMenuStatus {
    tauri::async_runtime::spawn_blocking(read_context_menu_status_impl)
        .await
        .unwrap_or_else(|_| ContextMenuStatus::default())
}

#[tauri::command]
pub(crate) async fn context_menu_set_enabled(enabled: bool) -> Result<ContextMenuStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        if enabled {
            write_context_menu_registry()
        } else {
            remove_context_menu_registry()
        }
    })
    .await
    .map_err(|error| format!("Настройка контекстного меню прервана: {error}"))?
}

/// Сохранённая конфигурация пунктов контекстного меню (для умного меню).
pub(crate) fn saved_config() -> ContextMenuConfig {
    read_saved_ctx_config()
}

/// Выполняет операцию умного меню для уже разрешённой цели, проверяя неизменность EXE.
pub(crate) fn run_smart_operation(
    app: &AppHandle,
    action: &str,
    resolved: &str,
    expected_exe: Option<&str>,
) -> Result<ContextActionSummary, String> {
    let target = resolve_context_target(resolved)?;
    if let Some(expected) = expected_exe {
        let actual = display_path(&target.exe_path);
        if !actual.eq_ignore_ascii_case(expected) {
            return Err("Игровой EXE изменился. Откройте меню заново.".into());
        }
    }
    let payload = ContextLaunchPayload {
        action: action.to_string(),
        target: resolved.to_string(),
        title: String::new(),
        section_badge: String::new(),
    };
    run_context_action_impl(app, &payload)
}

#[tauri::command]
pub(crate) async fn context_menu_config() -> ContextMenuConfig {
    tauri::async_runtime::spawn_blocking(read_saved_ctx_config)
        .await
        .unwrap_or_default()
}

#[tauri::command]
pub(crate) async fn set_context_menu_config(
    config: ContextMenuConfigInput,
) -> Result<ContextMenuConfig, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut full = ContextMenuConfig {
            supported: cfg!(target_os = "windows"),
            enabled: config.enabled,
            matches_current_exe: false,
            smart: config.smart,
            no_fg: config.no_fg,
            with_fg: config.with_fg,
            update: config.update,
            uninstall: config.uninstall,
            hv_add: config.hv_add,
            backup_saves: config.backup_saves,
            open_game_dir: config.open_game_dir,
            order: normalize_ctx_order(&config.order),
        };
        #[cfg(target_os = "windows")]
        {
            let hkcu = RegKey::predef(HKEY_CURRENT_USER);
            let mut paths = context_registry_paths();
            paths.push(CONTEXT_CONFIG_KEY);
            let backup = backup_registry_paths(&hkcu, &paths);
            let result = (|| -> Result<(), String> {
                save_ctx_config_state(&full)?;
                let status = if full.enabled {
                    write_context_menu_registry_with_config(&full)?
                } else {
                    remove_context_menu_registry()?
                };
                full.enabled = status.enabled;
                full.matches_current_exe = status.matches_current_exe;
                Ok(())
            })();
            if let Err(error) = result {
                let restore = restore_registry_backups(&hkcu, &backup);
                return Err(match restore {
                    Ok(()) => error,
                    Err(restore_error) => {
                        format!(
                            "{error}. Не удалось восстановить прежние настройки: {restore_error}"
                        )
                    }
                });
            }
        }
        Ok(full)
    })
    .await
    .map_err(|error| format!("Сохранение настроек контекстного меню прервано: {error}"))?
}

#[tauri::command]
pub(crate) fn context_launch_info(
    state: tauri::State<'_, ContextLaunchState>,
) -> Option<ContextLaunchPayload> {
    state.payload.clone()
}

#[tauri::command]
pub(crate) async fn context_launch_run(
    app: AppHandle,
    state: tauri::State<'_, ContextLaunchState>,
) -> Result<ContextActionSummary, String> {
    let payload = state
        .payload
        .clone()
        .ok_or_else(|| "Параметры контекстного запуска не заданы".to_string())?;
    {
        let mut started = state
            .started
            .lock()
            .map_err(|_| "Внутренняя ошибка блокировки состояния".to_string())?;
        if *started {
            return Err("Операция уже выполняется".to_string());
        }
        *started = true;
    }

    let app_clone = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let base_dir = app_clone
            .path()
            .app_local_data_dir()
            .unwrap_or_else(|_| std::env::temp_dir());
        let resources = match resolve_context_target(&payload.target) {
            Ok(target) => {
                let lock = crate::resource_lock::FileLock::acquire(&target.game_dir)?;
                (vec![target.game_dir, base_dir], Some(lock))
            }
            Err(_) => (vec![base_dir], None),
        };
        let _process_lock = resources.1;
        crate::jobs::run(
            &resources.0,
            "Действие контекстного меню",
            || run_context_action_impl(&app_clone, &payload),
        )?
    })
    .await
    .map_err(|e| format!("Ошибка фоновой задачи: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn parses_context_launch_cli_arguments() {
        let parsed = parse_context_launch_args_from([
            "Eclipse-Studio-v10.5.0.exe".to_string(),
            "--context-action".to_string(),
            "opti-no-fg-winmm".to_string(),
            r"C:\Users\Test\Desktop\DOOM The Dark Ages.url".to_string(),
        ])
        .unwrap();
        assert_eq!(parsed.action, "opti-no-fg-winmm");
        assert_eq!(parsed.section_badge, "OptiScaler");

        assert!(parse_context_launch_args_from(["app.exe".into()]).is_none());
        assert!(parse_context_launch_args_from([
            "app.exe".into(),
            "--context-action".into(),
            "unknown-cmd".into(),
            "C:\\game.exe".into(),
        ])
        .is_none());
    }

    #[test]
    fn extracts_steam_appid_from_url_variants() {
        assert_eq!(
            parse_steam_url_appid("steam://rungameid/3017860"),
            Some(3017860)
        );
        assert_eq!(parse_steam_url_appid("STEAM://RUN/1664220"), Some(1664220));
        assert_eq!(
            parse_steam_url_appid("steam://launch/2483190/Dialog"),
            Some(2483190)
        );
        assert_eq!(parse_steam_url_appid("https://example.com"), None);

        let ini =
            "[InternetShortcut]\r\nURL=steam://rungameid/3017860\r\nIconFile=C:\\icon.ico\r\n";
        let (url, icon) = parse_url_shortcut_fields(ini);
        assert_eq!(url.as_deref(), Some("steam://rungameid/3017860"));
        assert_eq!(icon.as_deref(), Some("C:\\icon.ico"));
    }

    #[test]
    fn resolves_exe_and_directory_targets() {
        let temp = tempfile::tempdir().unwrap();
        let game_dir = temp.path().join("MyGame");
        let ue_dir = game_dir.join("MyGame").join("Binaries").join("Win64");
        fs::create_dir_all(&ue_dir).unwrap();
        let shipping_exe = ue_dir.join("MyGame-Win64-Shipping.exe");
        fs::write(&shipping_exe, vec![0u8; 8192]).unwrap();
        fs::write(game_dir.join("MyGame.exe"), vec![0u8; 2048]).unwrap();

        let from_dir = resolve_context_target(&game_dir.to_string_lossy()).unwrap();
        assert_eq!(from_dir.exe_path, shipping_exe);

        let from_exe = resolve_context_target(&shipping_exe.to_string_lossy()).unwrap();
        assert_eq!(from_exe.exe_path, shipping_exe);
    }

    #[test]
    fn normalizes_ctx_order_and_groups() {
        let normalized = normalize_ctx_order(&[
            "openGameDir".into(),
            "noFg".into(),
            "noFg".into(),
            "invalidKey".into(),
        ]);
        assert_eq!(normalized.len(), 7);
        assert_eq!(normalized[0], "openGameDir");
        assert_eq!(normalized[1], "noFg");
        assert!(normalized.contains(&"backupSaves".to_string()));
        assert_eq!(ctx_action_group("noFg"), 1);
        assert_eq!(ctx_action_group("withFg"), 1);
        assert_eq!(ctx_action_group("update"), 2);
        assert_eq!(ctx_action_group("uninstall"), 2);
        assert_eq!(ctx_action_group("backupSaves"), 3);
        assert_eq!(ctx_action_group("openGameDir"), 3);
    }

    #[test]
    fn parses_new_context_actions() {
        let backup = parse_context_launch_args_from([
            "app.exe".into(),
            "--context-action".into(),
            "backup-saves".into(),
            "C:\\Games\\Cyberpunk.exe".into(),
        ])
        .unwrap();
        assert_eq!(backup.action, "backup-saves");
        assert_eq!(backup.section_badge, "Сохранения");

        let auto_fg = parse_context_launch_args_from([
            "app.exe".into(),
            "--context-action".into(),
            "opti-with-fg".into(),
            "C:\\Games\\Game".into(),
        ])
        .unwrap();
        assert_eq!(auto_fg.action, "opti-with-fg");
        assert_eq!(auto_fg.section_badge, "OptiScaler");

        let open_dir = parse_context_launch_args_from([
            "app.exe".into(),
            "--context-action".into(),
            "open-game-dir".into(),
            "C:\\Games\\Game.url".into(),
        ])
        .unwrap();
        assert_eq!(open_dir.action, "open-game-dir");
        assert_eq!(open_dir.section_badge, "Проводник");
    }
}
