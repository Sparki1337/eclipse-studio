//! Интеграция в контекстное меню Windows (HKCU) и быстрый запуск действий для ярлыков Steam, .lnk, .exe и папок.

use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};
use tauri::{AppHandle, Emitter, Manager};

use crate::{
    hypervisor, luatools,
    optiscaler::{
        self, OptiConfig, OptiInstallRequest,
    },
    steam_library,
};

#[cfg(target_os = "windows")]
use winreg::{enums::HKEY_CURRENT_USER, RegKey};

const CONTEXT_SUBMENU_KEY: &str = r"Software\Classes\EclipseStudio.ContextMenu";
const CONTEXT_SUBMENU_PROGID: &str = "EclipseStudio.ContextMenu";
#[cfg(target_os = "windows")]
const CONTEXT_HOST_KEYS: &[&str] = &[
    r"Software\Classes\lnkfile\shell\EclipseStudio",
    r"Software\Classes\InternetShortcut\shell\EclipseStudio",
    r"Software\Classes\exefile\shell\EclipseStudio",
    r"Software\Classes\Directory\shell\EclipseStudio",
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ContextMenuStatus {
    pub supported: bool,
    pub enabled: bool,
    pub exe_path: Option<String>,
    pub matches_current_exe: bool,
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
        "opti-no-fg-dxgi" => Some(("Установка профиля «БЕЗ FG»…", "OptiScaler")),
        "opti-with-fg-dxgi" => Some(("Установка профиля «С FG»…", "OptiScaler")),
        "opti-no-fg-winmm" => Some(("Установка профиля «БЕЗ FG» (Vulkan)…", "OptiScaler")),
        "opti-with-fg-winmm" => Some(("Установка профиля «С FG» (Vulkan)…", "OptiScaler")),
        "opti-update" => Some(("Проверка и обновление OptiScaler / FG…", "OptiScaler")),
        "opti-remove" => Some(("Удаление OptiScaler и восстановление…", "OptiScaler")),
        "hv-add" => Some(("Добавление игры в Гипервизор…", "Гипервизор")),
        _ => None,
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
fn extract_exe_from_args(args: &str) -> Option<PathBuf> {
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
fn decode_url_file_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) || (bytes.len() >= 4 && bytes[1] == 0 && bytes[3] == 0) {
        let body = bytes.strip_prefix(&[0xFF, 0xFE]).unwrap_or(bytes);
        let u16s: Vec<u16> = body
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.trim_start_matches('\u{feff}').to_string();
    }
    String::from_utf8_lossy(bytes).into_owned()
}

/// Извлекает поля URL и IconFile из INI-подобного .url ярлыка
fn parse_url_shortcut_fields(text: &str) -> (Option<String>, Option<String>) {
    let mut url = None;
    let mut icon_file = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some((k, v)) = trimmed.split_once('=') {
            let key = k.trim();
            let val = v.trim().trim_matches('"');
            if key.eq_ignore_ascii_case("URL") && !val.is_empty() && url.is_none() {
                url = Some(val.to_string());
            } else if key.eq_ignore_ascii_case("IconFile")
                && !val.is_empty()
                && icon_file.is_none()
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
    if !matches!(verb, "rungameid" | "run" | "launch" | "validate" | "install") {
        return None;
    }
    let id_token = parts.next()?.split(['?', '#']).next()?;
    let digits: String = id_token.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    digits.parse::<u64>().ok()
}

#[cfg(target_os = "windows")]
fn read_lnk_target(lnk_path: &Path) -> Result<(Option<PathBuf>, String, Option<PathBuf>), String> {
    use windows::{
        core::{Interface, PCWSTR},
        Win32::System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile,
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ,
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
            let mut wide_path: Vec<u16> = lnk_path.as_os_str().to_string_lossy().encode_utf16().collect();
            wide_path.push(0);
            persist
                .Load(PCWSTR(wide_path.as_ptr()), STGM_READ)
                .map_err(|e| format!("Не удалось загрузить ярлык .lnk: {e}"))?;

            let mut path_buf = vec![0u16; 4096];
            let target = if link
                .GetPath(&mut path_buf, std::ptr::null_mut(), 4) // SLGP_RAWPATH = 4
                .is_ok()
            {
                let end = path_buf.iter().position(|&c| c == 0).unwrap_or(path_buf.len());
                let s = String::from_utf16_lossy(&path_buf[..end]).trim().to_string();
                (!s.is_empty()).then(|| PathBuf::from(s))
            } else if link.GetPath(&mut path_buf, std::ptr::null_mut(), 0).is_ok() {
                let end = path_buf.iter().position(|&c| c == 0).unwrap_or(path_buf.len());
                let s = String::from_utf16_lossy(&path_buf[..end]).trim().to_string();
                (!s.is_empty()).then(|| PathBuf::from(s))
            } else {
                None
            };

            let mut args_buf = vec![0u16; 4096];
            let args = if link.GetArguments(&mut args_buf).is_ok() {
                let end = args_buf.iter().position(|&c| c == 0).unwrap_or(args_buf.len());
                String::from_utf16_lossy(&args_buf[..end]).trim().to_string()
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
fn read_lnk_target(_lnk_path: &Path) -> Result<(Option<PathBuf>, String, Option<PathBuf>), String> {
    Err("Чтение ярлыков .lnk поддерживается только в Windows".into())
}

/// Разрешает папку игры и целевой EXE для файла .url / .lnk / .exe / папки
pub(crate) fn resolve_context_target(raw_target: &str) -> Result<ResolvedContextTarget, String> {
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
                let icon_exe = icon_opt
                    .map(PathBuf::from)
                    .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) && p.is_file());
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
                let is_exe = t
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
                if is_exe {
                    // Если аргумент содержит другой игровой EXE — учитываем, иначе проверяем папку (UE Win64 vs прямой EXE)
                    let arg_exe = extract_exe_from_args(&args);
                    let parent = t.parent().unwrap_or(&t).to_path_buf();
                    let size = std::fs::metadata(&t).map(|m| m.len()).unwrap_or(0);
                    let has_ue_subdir = parent.join("Engine").is_dir()
                        || parent
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .is_some_and(|stem| parent.join(stem).join("Binaries").join("Win64").is_dir());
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
        "opti-no-fg-dxgi" | "opti-with-fg-dxgi" | "opti-no-fg-winmm" | "opti-with-fg-winmm" => {
            let with_fg = matches!(payload.action.as_str(), "opti-with-fg-dxgi" | "opti-with-fg-winmm");
            let proxy = if payload.action.ends_with("winmm") {
                "winmm.dll"
            } else {
                "dxgi.dll"
            };
            let current = optiscaler::inspect_game_with_exe_impl(&dir_str, Some(&exe_str))?;
            let config = build_opti_profile_config(&current.config, with_fg);

            emit_ctx_progress(app, "releases", "Поиск последнего Nightly-релиза OptiScaler…", 16.0);
            let rel_resp = optiscaler::load_releases_impl(&base_dir, "nightly", false);
            let latest_opti = rel_resp
                .releases
                .into_iter()
                .next()
                .ok_or_else(|| {
                    rel_resp
                        .error
                        .unwrap_or_else(|| "Не удалось получить список Nightly-релизов OptiScaler".into())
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
                config: config.clone(),
            };
            optiscaler::install_optiscaler_impl(&base_dir, &req, Some(app))?;

            emit_ctx_progress(app, "mfg", "Установка MFG Unlocker…", 64.0);
            let mfg_rel = optiscaler::load_mfg_releases_impl(&base_dir, false)
                .releases
                .into_iter()
                .next();
            let mfg_tag = mfg_rel.as_ref().map(|r| r.tag.clone()).unwrap_or_else(|| "latest".into());
            optiscaler::install_mfg_unlocker_impl(
                &base_dir,
                &exe_str,
                mfg_rel.as_ref().map(|r| r.tag.clone()),
                mfg_rel.as_ref().map(|r| r.asset_name.clone()),
                mfg_rel.as_ref().map(|r| r.download_url.clone()),
                Some(app),
            )?;

            emit_ctx_progress(app, "xefg", "Установка dlssg-to-xefg…", 82.0);
            let xefg_rel = optiscaler::load_xefg_releases_impl(&base_dir, false)
                .releases
                .into_iter()
                .next();
            let xefg_tag = xefg_rel
                .as_ref()
                .map(|r| r.tag.clone())
                .unwrap_or_else(|| "latest".into());
            optiscaler::install_xefg_impl(
                &base_dir,
                &exe_str,
                xefg_rel.as_ref().map(|r| r.tag.clone()),
                xefg_rel.as_ref().map(|r| r.asset_name.clone()),
                xefg_rel.as_ref().map(|r| r.download_url.clone()),
                Some(app),
            )?;

            emit_ctx_progress(app, "done", "Завершение настройки OptiScaler.ini…", 100.0);
            let profile_name = if with_fg { "«С FG»" } else { "«БЕЗ FG»" };
            Ok(ContextActionSummary {
                title: format!("Профиль {profile_name} установлен"),
                subtitle: "Все последние компоненты загружены и настроены.".to_string(),
                game_dir: dir_str,
                items: vec![
                    ContextSummaryItem {
                        label: "OptiScaler".to_string(),
                        value: format!("{} ({proxy})", latest_opti.tag),
                    },
                    ContextSummaryItem {
                        label: "MFG Unlocker".to_string(),
                        value: mfg_tag,
                    },
                    ContextSummaryItem {
                        label: "dlssg-to-xefg".to_string(),
                        value: xefg_tag,
                    },
                ],
            })
        }
        "opti-update" => {
            let current = optiscaler::inspect_game_with_exe_impl(&dir_str, Some(&exe_str))?;
            let channel = match current.installed_channel.as_deref() {
                Some("stable") => "stable",
                _ => "nightly",
            };
            let proxy = current
                .installed_proxy
                .clone()
                .unwrap_or_else(|| "dxgi.dll".to_string());

            emit_ctx_progress(app, "releases", "Проверка последней версии OptiScaler…", 18.0);
            let rel_resp = optiscaler::load_releases_impl(&base_dir, channel, true);
            let latest_opti = rel_resp
                .releases
                .into_iter()
                .next()
                .ok_or_else(|| {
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
                config: current.config.clone(),
            };
            optiscaler::install_optiscaler_impl(&base_dir, &req, Some(app))?;

            let mut items = vec![ContextSummaryItem {
                label: "OptiScaler".to_string(),
                value: format!("{} ({proxy})", latest_opti.tag),
            }];

            if current.mfg_unlocker_installed {
                emit_ctx_progress(app, "mfg", "Обновление MFG Unlocker…", 65.0);
                let mfg_rel = optiscaler::load_mfg_releases_impl(&base_dir, true)
                    .releases
                    .into_iter()
                    .next();
                let mfg_tag = mfg_rel.as_ref().map(|r| r.tag.clone()).unwrap_or_else(|| "latest".into());
                optiscaler::install_mfg_unlocker_impl(
                    &base_dir,
                    &exe_str,
                    mfg_rel.as_ref().map(|r| r.tag.clone()),
                    mfg_rel.as_ref().map(|r| r.asset_name.clone()),
                    mfg_rel.as_ref().map(|r| r.download_url.clone()),
                    Some(app),
                )?;
                items.push(ContextSummaryItem {
                    label: "MFG Unlocker".to_string(),
                    value: mfg_tag,
                });
            }

            if current.xefg_installed {
                emit_ctx_progress(app, "xefg", "Обновление dlssg-to-xefg…", 84.0);
                let xefg_rel = optiscaler::load_xefg_releases_impl(&base_dir, true)
                    .releases
                    .into_iter()
                    .next();
                let xefg_tag = xefg_rel
                    .as_ref()
                    .map(|r| r.tag.clone())
                    .unwrap_or_else(|| "latest".into());
                optiscaler::install_xefg_impl(
                    &base_dir,
                    &exe_str,
                    xefg_rel.as_ref().map(|r| r.tag.clone()),
                    xefg_rel.as_ref().map(|r| r.asset_name.clone()),
                    xefg_rel.as_ref().map(|r| r.download_url.clone()),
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
                subtitle: "Актуальные компоненты установлены с сохранением ваших настроек.".to_string(),
                game_dir: dir_str,
                items,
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
            })
        }
        "hv-add" => {
            emit_ctx_progress(app, "hv", "Добавление игры и подготовка Eclipse-HV…", 55.0);
            hypervisor::add_game(app.clone(), exe_str.clone(), Some(false), None)?;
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
            })
        }
        _ => Err(format!("Неизвестное действие контекстного меню: {}", payload.action)),
    }
}

#[cfg(target_os = "windows")]
fn notify_shell_associations() {
    use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
}

#[cfg(target_os = "windows")]
fn read_context_menu_status_impl() -> ContextMenuStatus {
    let current_exe = std::env::current_exe()
        .ok()
        .map(|p| display_path(&p));
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let cmd_path = format!(r"{CONTEXT_SUBMENU_KEY}\shell\01_opti_no_fg_dxgi\command");
    let registered_exe = hkcu
        .open_subkey(&cmd_path)
        .ok()
        .and_then(|k| k.get_value::<String, _>("").ok())
        .and_then(|cmd| extract_exe_from_command(&cmd));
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
fn write_context_menu_registry() -> Result<ContextMenuStatus, String> {
    let current_exe = std::env::current_exe()
        .map_err(|e| format!("Не удалось определить путь к EXE приложения: {e}"))?;
    let exe_str = display_path(&current_exe);
    let icon_val = format!("\"{exe_str}\",0");
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);

    // 1. Очищаем старую ветку подменю и создаём актуальную в HKCU\Software\Classes
    let _ = hkcu.delete_subkey_all(CONTEXT_SUBMENU_KEY);
    let (submenu_root, _) = hkcu
        .create_subkey(CONTEXT_SUBMENU_KEY)
        .map_err(|e| format!("Не удалось создать ветку контекстного меню в реестре: {e}"))?;
    let (shell_root, _) = submenu_root
        .create_subkey("shell")
        .map_err(|e| format!("Не удалось создать shell-ветку подменю: {e}"))?;

    let items: &[(&str, &str, &str, bool)] = &[
        ("01_opti_no_fg_dxgi", "OptiScaler: БЕЗ FG (dxgi.dll)", "opti-no-fg-dxgi", false),
        ("02_opti_with_fg_dxgi", "OptiScaler: С FG (dxgi.dll)", "opti-with-fg-dxgi", false),
        ("03_opti_no_fg_winmm", "OptiScaler: БЕЗ FG (winmm.dll · Vulkan)", "opti-no-fg-winmm", false),
        ("04_opti_with_fg_winmm", "OptiScaler: С FG (winmm.dll · Vulkan)", "opti-with-fg-winmm", false),
        ("05_opti_update", "Проверить и обновить OptiScaler / FG", "opti-update", true),
        ("06_opti_remove", "Удалить OptiScaler и восстановить файлы", "opti-remove", false),
        ("07_hv_add", "Добавить в Гипервизор (Eclipse-HV)", "hv-add", true),
    ];

    for (key_name, label, action, sep_before) in items {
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

    // 2. Подключаем подменю ко всем типам ярлыков и игровых файлов без прав администратора
    for host in CONTEXT_HOST_KEYS {
        let (host_key, _) = hkcu
            .create_subkey(host)
            .map_err(|e| format!("Не удалось зарегистрировать контекстное меню ({host}): {e}"))?;
        let _ = host_key.delete_subkey_all("command");
        let _ = host_key.delete_value("SubCommands");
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

#[cfg(target_os = "windows")]
fn remove_context_menu_registry() -> Result<ContextMenuStatus, String> {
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
pub(crate) fn context_menu_status() -> ContextMenuStatus {
    read_context_menu_status_impl()
}

#[tauri::command]
pub(crate) fn context_menu_set_enabled(enabled: bool) -> Result<ContextMenuStatus, String> {
    if enabled {
        write_context_menu_registry()
    } else {
        remove_context_menu_registry()
    }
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
    tauri::async_runtime::spawn_blocking(move || run_context_action_impl(&app_clone, &payload))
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
        assert_eq!(parse_steam_url_appid("steam://rungameid/3017860"), Some(3017860));
        assert_eq!(parse_steam_url_appid("STEAM://RUN/1664220"), Some(1664220));
        assert_eq!(
            parse_steam_url_appid("steam://launch/2483190/Dialog"),
            Some(2483190)
        );
        assert_eq!(parse_steam_url_appid("https://example.com"), None);

        let ini = "[InternetShortcut]\r\nURL=steam://rungameid/3017860\r\nIconFile=C:\\icon.ico\r\n";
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
}
