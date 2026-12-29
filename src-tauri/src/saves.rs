//! Менеджер сохранений: сканирование известных папок, архивация и восстановление.

use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fs::{self, File},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use walkdir::{DirEntry, WalkDir};

const SAVE_MANIFEST_NAME: &str = "cgs-save-manifest.json";
const MAX_RESTORE_FILES: usize = 250_000;
const MAX_RESTORE_BYTES: u64 = 10 * 1024 * 1024 * 1024;
const MAX_GAME_BACKUPS: usize = 5;

#[path = "save_safety.rs"]
mod save_safety;

#[path = "quick_restore.rs"]
pub(crate) mod quick_restore;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SaveManifest {
    schema_version: u32,
    created_unix: u64,
    items: Vec<SaveManifestItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SaveManifestItem {
    folder: String,
    target: String,
}

#[cfg(target_os = "windows")]
#[allow(unused_imports)]
use std::os::windows::process::CommandExt;

#[derive(Clone)]
struct SaveCandidate {
    label: String,
    category: String,
    path: PathBuf,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveLocation {
    pub id: String,
    pub label: String,
    pub category: String,
    pub path: String,
    pub file_count: u64,
    pub total_bytes: u64,
    pub modified_unix: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveArchiveResult {
    pub success: bool,
    pub status: String,
    pub skipped: Vec<String>,
    pub copied_files: u64,
    pub backup_path: Option<String>,
    pub message: String,
    pub logs: Vec<String>,
    pub archive_path: Option<String>,
}

impl SaveArchiveResult {
    fn error(message: impl Into<String>, logs: Vec<String>) -> Self {
        Self {
            success: false,
            status: "failed".into(),
            skipped: logs.clone(),
            copied_files: 0,
            backup_path: None,
            message: message.into(),
            logs,
            archive_path: None,
        }
    }
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn add_candidate(
    candidates: &mut BTreeMap<String, SaveCandidate>,
    path: PathBuf,
    label: impl Into<String>,
    category: impl Into<String>,
) {
    if !path.is_dir() {
        return;
    }
    let key = path.to_string_lossy().replace('/', "\\").to_lowercase();
    candidates.entry(key).or_insert_with(|| SaveCandidate {
        label: label.into(),
        category: category.into(),
        path,
    });
}

fn add_named_roots(candidates: &mut BTreeMap<String, SaveCandidate>, base: &Path, category: &str) {
    let names = [
        ("Goldberg SteamEmu Saves", "Goldberg SteamEmu"),
        ("GSE Saves", "Goldberg / GSE"),
        ("SmartSteamEmu", "SmartSteamEmu"),
        ("SteamEmu", "SteamEmu"),
        ("CODEX", "CODEX"),
        ("EMPRESS", "EMPRESS"),
        ("RUNE", "RUNE"),
        ("FLT", "FLT"),
        ("TENOKE", "TENOKE"),
        ("SKIDROW", "SKIDROW"),
        ("OnlineFix", "OnlineFix"),
        ("0xdeadc0de", "0xdeadc0de"),
    ];
    for (directory, label) in names {
        add_candidate(candidates, base.join(directory), label, category);
    }
}

fn ignored_save_directory_name(name: &OsStr) -> bool {
    let name = name.to_string_lossy().to_lowercase();
    matches!(
        name.as_str(),
        "cache"
            | "crocodile gena backups"
            | "eclipse studio backups"
            | "caches"
            | "cache_data"
            | "code cache"
            | "component_crx_cache"
            | "gpucache"
            | "dawncache"
            | "shadercache"
            | "dxcache"
            | "dx12cache"
            | "glcache"
            | "vkcache"
            | "nvidiacache"
            | "pipelinecache"
            | "webcache"
            | "cefcache"
            | "cef"
            | "webhelper"
            | "blob_storage"
            | "service worker"
            | "local storage"
            | "session storage"
            | "indexeddb"
            | "platformprocess"
            | "crashpad"
            | "crashes"
            | "crashreports"
            | "crashreportclient"
            | "crashdumps"
            | "dumps"
            | "minidumps"
            | "screenshots"
            | "screenshot"
            | "capture"
            | "captures"
            | "recordings"
            | "videos"
            | "bench-data"
            | "launcher"
            | "analytics"
            | "diagnostics"
            | "telemetry"
            | "temp"
            | "tmp"
            | "logs"
            | "log"
    ) || name.ends_with("_cache")
        || name.ends_with("cache")
}

/// Отсеивает системные каталоги и папки стороннего ПО, не являющиеся сохранениями игр.
fn is_non_game_vendor_or_app(name: &OsStr) -> bool {
    let lower = name.to_string_lossy().trim().to_lowercase();
    if lower.is_empty() || lower.starts_with('.') {
        return true;
    }
    matches!(
        lower.as_str(),
        "microsoft"
            | "windows"
            | "windowsapps"
            | "amd"
            | "nvidia"
            | "nvidia corporation"
            | "intel"
            | "google"
            | "mozilla"
            | "adobe"
            | "oracle"
            | "sun"
            | "apple"
            | "apple computer"
            | "unity"
            | "valve"
            | "steam"
            | "discord"
            | "spotify"
            | "telegram desktop"
            | "bravesoftware"
            | "chromium"
            | "opera software"
            | "yandex"
            | "vivaldi"
            | "logitech"
            | "razer"
            | "corsair"
            | "asus"
            | "msi"
            | "gigabyte"
            | "realtek"
            | "creative"
            | "autodesk"
            | "jetbrains"
            | "python"
            | "docker"
            | "git"
            | "github"
            | "vscode"
            | "code"
            | "cursor"
            | "antigravity"
            | "cline"
            | "codex"
            | "deepseek-harness"
            | "atomic_chat"
            | "lightshot"
            | "mumusharedfolder"
            | "virtual machines"
            | "vmware"
            | "virtualbox"
            | "eclipse studio"
            | "eclipse studio backups"
            | "crocodile gena backups"
            | "crocodile gena studio"
            | "crashreportclient"
            | "epicgameslauncher"
            | "epicwebhelper"
            | "ubisoft game launcher"
            | "ea desktop"
            | "battle.net"
            | "gog.com"
            | "rockstar games launcher"
            | "zoom"
            | "obs-studio"
            | "anydesk"
            | "teamviewer"
            | "7-zip"
            | "winrar"
            | "notepad++"
            | "powertoys"
            | "internet explorer"
            | "cryptneturlcache"
            | "cryptnetflushcache"
            | "packages"
            | "squirreltemp"
            | "d3dscache"
            | "elevateddiagnostics"
            | "comms"
            | "connecteddevicesplatform"
            | "speech"
            | "temp"
            | "programs"
            | "my music"
            | "my pictures"
            | "my videos"
            | "custom office templates"
            | "visual studio"
            | "visual studio 2022"
            | "visual studio 2026"
            | "iisexpress"
            | "fiddler2"
            | "obs"
            | "bandicam"
            | "sharex"
            | "rainmeter"
            | "stardock"
            | "fences"
    ) || matches!(
        lower.as_str(),
        concat!("power", "shell") | concat!("windows", "power", "shell")
    ) || lower.starts_with("microsoft ")
        || lower.starts_with("adobe ")
        || lower.starts_with("visual studio ")
        || lower.starts_with("python")
}

fn is_steam_system_appid(appid: u64) -> bool {
    matches!(appid, 0 | 7 | 480 | 760 | 228980 | 241100 | 250820 | 431960)
}

fn ignored_save_entry(entry: &DirEntry) -> bool {
    if entry.depth() == 0 {
        return false;
    }
    if entry.file_type().is_dir() {
        return ignored_save_directory_name(entry.file_name());
    }
    let name = entry.file_name().to_string_lossy().to_lowercase();
    name == "lockfile"
        || name == "desktop.ini"
        || name == "thumbs.db"
        || name == ".ds_store"
        || name.starts_with("singleton")
        || name.ends_with(".lock")
        || name.ends_with(".tmp")
        || name.ends_with(".dmp")
        || name.ends_with(".mdmp")
        || name.ends_with(".log")
        || name.ends_with(".etl")
        || name.ends_with(".exe")
        || name.ends_with(".dll")
        || name.ends_with(".pdb")
        || name.ends_with(".msi")
}

fn looks_like_steam_id64(name: &str) -> bool {
    name.len() == 17 && name.starts_with("7656119") && name.chars().all(|c| c.is_ascii_digit())
}

fn looks_like_save_subfolder(name: &str) -> bool {
    let lower = name.to_lowercase();
    looks_like_steam_id64(&lower)
        || matches!(
            lower.as_str(),
            "save"
                | "saves"
                | "savegame"
                | "savegames"
                | "savedata"
                | "save-backups"
                | "profile"
                | "profiles"
                | "slot"
                | "slots"
                | "autosave"
                | "checkpoint"
                | "remote"
                | "base"
                | "user"
                | "userdata"
        )
        || lower.contains("save")
}

fn looks_like_save_file(name: &str) -> bool {
    let lower = name.to_lowercase();
    if lower == "remotecache.vdf" || lower == "steam_autocloud.vdf" {
        return false;
    }
    for ext in [
        ".sav",
        ".save",
        ".slot",
        ".sii",
        ".sl2",
        ".co2",
        ".ess",
        ".fos",
        ".skse",
        ".f4se",
        ".es3",
        ".gd",
        ".rpgsave",
        ".sol",
        ".wld",
        ".plr",
        ".prof",
        ".profile",
        ".dat",
        ".bin",
        ".json",
        ".xml",
        ".cfg",
        ".ini",
        ".db",
        ".sqlite",
        ".sqlite3",
        ".bkp",
        ".backup",
        ".state",
        ".progress",
        ".data",
        ".000",
        ".001",
        ".s00",
        ".pcs",
        ".fs",
        ".gs",
    ] {
        if lower.ends_with(ext) {
            return true;
        }
    }
    lower.contains("save") || lower.contains("profile") || lower.contains("slot")
}

/// Проверяет, похожа ли папка на реальный каталог игровых сохранений (отсеивает случайный софт).
fn looks_like_game_save_dir(path: &Path) -> bool {
    let mut has_save_signal = false;
    let mut inspected = 0usize;
    for entry in WalkDir::new(path)
        .max_depth(3)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 0 {
                true
            } else if e.file_type().is_dir() {
                !ignored_save_directory_name(e.file_name())
            } else {
                true
            }
        })
        .filter_map(Result::ok)
    {
        if entry.depth() == 0 {
            continue;
        }
        inspected += 1;
        if inspected > 250 {
            break;
        }
        let name = entry.file_name().to_string_lossy();
        if entry.file_type().is_dir() {
            if looks_like_save_subfolder(&name) {
                has_save_signal = true;
            }
        } else if entry.file_type().is_file() {
            let lower = name.to_lowercase();
            // Отбрасываем папки, содержащие бинарники программ
            if lower.ends_with(".exe") || lower.ends_with(".dll") || lower.ends_with(".msi") {
                return false;
            }
            if ignored_save_entry(&entry) {
                continue;
            }
            if looks_like_save_file(&lower) {
                has_save_signal = true;
            }
        }
    }
    has_save_signal
}

fn load_steam_appid_map() -> BTreeMap<u64, String> {
    let mut map = BTreeMap::new();
    let steam = crate::luatools::resolve_steam_path(None);
    if let Ok(scan) = crate::steam_library::scan_libraries(steam.as_deref(), None) {
        for game in scan.games {
            if !game.name.trim().is_empty() {
                map.insert(game.appid, game.name);
            }
        }
    }
    map
}

/// Разворачивает корневые каталоги сохранений до конкретных игр (включая вложенность Издатель -> Игра).
fn add_publisher_or_game_children(
    candidates: &mut BTreeMap<String, SaveCandidate>,
    root: &Path,
    category: &str,
    require_save_signal: bool,
    known_game_keys: &[String],
) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten().filter(|e| e.path().is_dir()) {
        let name_os = entry.file_name();
        if ignored_save_directory_name(&name_os) || is_non_game_vendor_or_app(&name_os) {
            continue;
        }
        let name = name_os.to_string_lossy().into_owned();
        if name.eq_ignore_ascii_case("my games") || name.eq_ignore_ascii_case("savedgames") {
            continue;
        }
        let path = entry.path();

        let direct_save_files = fs::read_dir(&path)
            .map(|items| {
                items.flatten().any(|item| {
                    item.path().is_file()
                        && looks_like_save_file(&item.file_name().to_string_lossy())
                })
            })
            .unwrap_or(false);

        let child_dirs: Vec<PathBuf> = fs::read_dir(&path)
            .map(|items| {
                items
                    .flatten()
                    .filter(|item| {
                        item.path().is_dir()
                            && !ignored_save_directory_name(&item.file_name())
                            && !is_non_game_vendor_or_app(&item.file_name())
                    })
                    .map(|item| item.path())
                    .collect()
            })
            .unwrap_or_default();

        // Определяем, является ли папка обёрткой издателя (например, "id Software" -> ["DOOMTheDarkAges"]),
        // а не папкой самой игры с подпапками "Saves" / "7656119..."
        let is_publisher_wrapper = !direct_save_files
            && !child_dirs.is_empty()
            && child_dirs.iter().all(|child| {
                let cname = child
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                !looks_like_save_subfolder(&cname)
            });

        if is_publisher_wrapper {
            for child in child_dirs {
                let child_name = child
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let matches_known = !known_game_keys.is_empty()
                    && dir_name_matches_game(&child_name, known_game_keys);
                if !require_save_signal || matches_known || looks_like_game_save_dir(&child) {
                    add_candidate(
                        candidates,
                        child,
                        format!("{name} / {child_name}"),
                        category,
                    );
                }
            }
        } else {
            let matches_known =
                !known_game_keys.is_empty() && dir_name_matches_game(&name, known_game_keys);
            if !require_save_signal || matches_known || looks_like_game_save_dir(&path) {
                add_candidate(candidates, path, name, category);
            }
        }
    }
}

fn add_local_low_games(candidates: &mut BTreeMap<String, SaveCandidate>, local_low: &Path) {
    let Ok(companies) = fs::read_dir(local_low) else {
        return;
    };
    for company in companies.flatten().filter(|item| item.path().is_dir()) {
        let company_os = company.file_name();
        if ignored_save_directory_name(&company_os) || is_non_game_vendor_or_app(&company_os) {
            continue;
        }
        let company_path = company.path();
        let company_name = company_os.to_string_lossy().into_owned();
        let has_direct_save = fs::read_dir(&company_path)
            .map(|items| {
                items.flatten().any(|item| {
                    item.path().is_file()
                        && looks_like_save_file(&item.file_name().to_string_lossy())
                })
            })
            .unwrap_or(false);
        if has_direct_save && looks_like_game_save_dir(&company_path) {
            add_candidate(
                candidates,
                company_path,
                format!("Unity · {company_name}"),
                "Unity / LocalLow",
            );
            continue;
        }

        if let Ok(games) = fs::read_dir(&company_path) {
            for game in games.flatten().filter(|item| item.path().is_dir()) {
                let game_os = game.file_name();
                if ignored_save_directory_name(&game_os) || is_non_game_vendor_or_app(&game_os) {
                    continue;
                }
                let game_path = game.path();
                if !looks_like_game_save_dir(&game_path) {
                    continue;
                }
                let game_name = game_os.to_string_lossy().into_owned();
                add_candidate(
                    candidates,
                    game_path,
                    format!("Unity · {company_name} / {game_name}"),
                    "Unity / LocalLow",
                );
            }
        }
    }
}

/// Сканирует Steam userdata по отдельным AppID игр, исключая системные утилиты Steam.
fn add_steam_userdata_games(
    candidates: &mut BTreeMap<String, SaveCandidate>,
    steam_names: &BTreeMap<u64, String>,
) {
    let mut steam_roots = Vec::new();
    if let Some(steam) = crate::luatools::resolve_steam_path(None) {
        steam_roots.push(steam);
    }
    if let Some(pf86) = env_path("ProgramFiles(x86)") {
        let fallback = pf86.join("Steam");
        if !steam_roots.iter().any(|p| p == &fallback) {
            steam_roots.push(fallback);
        }
    }

    for steam in steam_roots {
        let userdata = steam.join("userdata");
        let Ok(users) = fs::read_dir(&userdata) else {
            continue;
        };
        for user in users.flatten().filter(|e| e.path().is_dir()) {
            let Ok(apps) = fs::read_dir(user.path()) else {
                continue;
            };
            for app in apps.flatten().filter(|e| e.path().is_dir()) {
                let Ok(appid) = app.file_name().to_string_lossy().parse::<u64>() else {
                    continue;
                };
                if is_steam_system_appid(appid) {
                    continue;
                }
                let app_path = app.path();
                let remote = app_path.join("remote");
                let target = if remote.is_dir() && directory_stats(&remote).0 > 0 {
                    remote
                } else if steam_names.contains_key(&appid) && looks_like_game_save_dir(&app_path) {
                    app_path
                } else {
                    continue;
                };

                let label = match steam_names.get(&appid) {
                    Some(name) => format!("{name} (Steam {appid})"),
                    None => format!("Steam AppID {appid}"),
                };
                add_candidate(candidates, target, label, "Steam Cloud / userdata");
            }
        }
    }
}

fn collect_candidates() -> BTreeMap<String, SaveCandidate> {
    let mut candidates = BTreeMap::new();
    let steam_names = load_steam_appid_map();
    let known_game_keys: Vec<String> = steam_names
        .values()
        .flat_map(|name| build_game_match_keys(name, None))
        .collect();

    if let Some(user) = env_path("USERPROFILE") {
        add_publisher_or_game_children(
            &mut candidates,
            &user.join("Saved Games"),
            "Saved Games",
            false,
            &known_game_keys,
        );
        add_publisher_or_game_children(
            &mut candidates,
            &user.join("Documents").join("My Games"),
            "Documents / My Games",
            false,
            &known_game_keys,
        );
        add_publisher_or_game_children(
            &mut candidates,
            &user.join("Documents").join("SavedGames"),
            "Documents / My Games",
            false,
            &known_game_keys,
        );
        add_publisher_or_game_children(
            &mut candidates,
            &user.join("Documents"),
            "Documents",
            true,
            &known_game_keys,
        );
    }
    if let Some(one_drive) = env_path("OneDrive") {
        add_publisher_or_game_children(
            &mut candidates,
            &one_drive.join("Documents").join("My Games"),
            "OneDrive / My Games",
            false,
            &known_game_keys,
        );
    }

    if let Some(roaming) = env_path("APPDATA") {
        add_named_roots(&mut candidates, &roaming, "Эмуляторы и репаки");
        let godot = roaming.join("Godot").join("app_userdata");
        if godot.is_dir() {
            add_publisher_or_game_children(
                &mut candidates,
                &godot,
                "Godot",
                false,
                &known_game_keys,
            );
        }
    }

    if let Some(local) = env_path("LOCALAPPDATA") {
        add_named_roots(&mut candidates, &local, "Эмуляторы и репаки");
        if let Some(app_data) = local.parent() {
            add_local_low_games(&mut candidates, &app_data.join("LocalLow"));
        }
        if let Ok(items) = fs::read_dir(&local) {
            for item in items.flatten().filter(|item| item.path().is_dir()) {
                let item_os = item.file_name();
                if ignored_save_directory_name(&item_os) || is_non_game_vendor_or_app(&item_os) {
                    continue;
                }
                let root = item.path();
                let game = item_os.to_string_lossy().into_owned();
                for suffix in [
                    ["Saved", "SaveGames"],
                    ["Saved", "SaveGame"],
                    ["Saved", "Saves"],
                ] {
                    let path = root.join(suffix[0]).join(suffix[1]);
                    if path.is_dir() {
                        add_candidate(
                            &mut candidates,
                            path,
                            format!("{game} / {}", suffix[1]),
                            "Unreal Engine / Local",
                        );
                    }
                }
            }
        }
    }

    if let Some(public) = env_path("PUBLIC") {
        let documents = public.join("Documents");
        for (path, label) in [
            (documents.join("Steam").join("CODEX"), "Steam / CODEX"),
            (documents.join("Steam").join("RUNE"), "Steam / RUNE"),
            (documents.join("Steam").join("FLT"), "Steam / FLT"),
            (documents.join("Steam").join("TENOKE"), "Steam / TENOKE"),
            (documents.join("EMPRESS"), "EMPRESS"),
            (documents.join("OnlineFix"), "OnlineFix"),
        ] {
            add_candidate(&mut candidates, path, label, "Эмуляторы и репаки");
        }
    }

    if let Some(program_data) = env_path("PROGRAMDATA") {
        for (directory, label) in [
            ("RLD!", "Steam / RLD!"),
            ("Player", "Steam / Player"),
            ("CODEX", "Steam / CODEX"),
        ] {
            add_candidate(
                &mut candidates,
                program_data.join("Steam").join(directory),
                label,
                "Эмуляторы и репаки",
            );
        }
    }

    add_steam_userdata_games(&mut candidates, &steam_names);

    for (name, root) in known_roots() {
        if name == "SavedGames" {
            add_publisher_or_game_children(
                &mut candidates,
                &root,
                "Saved Games",
                false,
                &known_game_keys,
            );
        } else {
            for suffix in ["My Games", "SavedGames"] {
                add_publisher_or_game_children(
                    &mut candidates,
                    &root.join(suffix),
                    &format!("Documents / {suffix}"),
                    false,
                    &known_game_keys,
                );
            }
            add_publisher_or_game_children(
                &mut candidates,
                &root,
                "Documents",
                true,
                &known_game_keys,
            );
        }
    }

    candidates
}

fn directory_stats(path: &Path) -> (u64, u64, Option<u64>) {
    let mut files = 0u64;
    let mut bytes = 0u64;
    let mut modified = None;
    for entry in WalkDir::new(path)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| !ignored_save_entry(entry))
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file())
    {
        if let Ok(metadata) = entry.metadata() {
            files += 1;
            bytes = bytes.saturating_add(metadata.len());
            if let Ok(time) = metadata.modified() {
                if let Ok(value) = time.duration_since(UNIX_EPOCH) {
                    modified = Some(modified.unwrap_or(0).max(value.as_secs()));
                }
            }
        }
    }
    (files, bytes, modified)
}

/// Открывает папку сохранения в Проводнике (или выделяет файл, если передан путь к файлу).
#[tauri::command]
pub async fn open_save_directory(path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || open_save_directory_blocking(path))
        .await
        .map_err(|error| format!("Открытие папки прервано: {error}"))?
}

fn open_save_directory_blocking(path: String) -> Result<(), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("Укажите путь к папке сохранения".into());
    }
    let target = PathBuf::from(trimmed);
    if !target.exists() {
        return Err("Папка сохранения не найдена".into());
    }
    #[cfg(target_os = "windows")]
    let mut command = {
        use std::process::Command;
        let mut command = Command::new("explorer.exe");
        if target.is_dir() {
            command.arg(&target);
        } else {
            command.arg(format!("/select,{}", target.display()));
        }
        command
    };
    #[cfg(target_os = "linux")]
    let mut command = {
        use std::process::Command;
        let mut command = Command::new("xdg-open");
        command.arg(&target);
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        use std::process::Command;
        let mut command = Command::new("open");
        command.arg(&target);
        command
    };
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("Не удалось открыть папку: {error}"))
}

#[tauri::command]
pub async fn scan_save_locations(app: tauri::AppHandle) -> Result<Vec<SaveLocation>, String> {
    tauri::async_runtime::spawn_blocking(move || scan_save_locations_with_options(&app))
        .await
        .map_err(|error| format!("Сканирование прервано: {error}"))?
}

fn stable_hash(path: &Path) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in path.to_string_lossy().to_lowercase().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

#[tauri::command]
pub async fn pick_save_archive(format: String) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || pick_save_archive_blocking(format))
        .await
        .map_err(|error| format!("Диалог выбора прерван: {error}"))?
}

fn pick_save_archive_blocking(format: String) -> Result<Option<String>, String> {
    let format = if format.eq_ignore_ascii_case("rar") {
        "rar"
    } else {
        "zip"
    };
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_secs())
        .unwrap_or(0);
    let default_name = format!("CrocodileGena-Saves-{stamp}.{format}");
    crate::native_dialog::save_archive_file(
        "Сохранить архив игровых сохранений",
        &default_name,
        format,
    )
}

#[tauri::command]
pub async fn pick_save_restore_archive() -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(pick_save_restore_archive_blocking)
        .await
        .map_err(|error| format!("Диалог выбора прерван: {error}"))?
}

fn pick_save_restore_archive_blocking() -> Result<Option<String>, String> {
    Ok(crate::native_dialog::pick_supported_files(
        "Выберите архив сохранений Crocodile Gena Studio",
        &["zip", "rar"],
        false,
        false,
    )?
    .into_iter()
    .next())
}

fn known_roots() -> Vec<(&'static str, PathBuf)> {
    let mut roots = Vec::new();
    #[cfg(windows)]
    {
        use windows::Win32::{
            System::Com::CoTaskMemFree,
            UI::Shell::{
                FOLDERID_Documents, FOLDERID_SavedGames, SHGetKnownFolderPath, KF_FLAG_DEFAULT,
            },
        };
        for (name, id) in [
            ("Documents", FOLDERID_Documents),
            ("SavedGames", FOLDERID_SavedGames),
        ] {
            unsafe {
                if let Ok(value) = SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None) {
                    if let Ok(text) = value.to_string() {
                        roots.push((name, PathBuf::from(text)));
                    }
                    CoTaskMemFree(Some(value.0 as *const _));
                }
            }
        }
    }
    roots
}
fn portable_roots() -> Vec<(&'static str, PathBuf)> {
    let mut roots = [
        "LOCALAPPDATA",
        "APPDATA",
        "USERPROFILE",
        "OneDrive",
        "PUBLIC",
        "PROGRAMDATA",
        "ProgramFiles(x86)",
    ]
    .into_iter()
    .filter_map(|name| env_path(name).map(|root| (name, root)))
    .collect::<Vec<_>>();
    roots.extend(known_roots());
    if let Some(steam) = crate::luatools::resolve_steam_path(None) {
        roots.push(("SteamUserdata", steam.join("userdata")));
    }
    roots.sort_by_key(|(_, root)| std::cmp::Reverse(root.as_os_str().len()));
    roots
}
fn portable_path(path: &Path) -> String {
    for (name, root) in portable_roots() {
        if let Ok(relative) = path.strip_prefix(&root) {
            return if relative.as_os_str().is_empty() {
                format!("{{{name}}}")
            } else {
                format!(
                    "{{{name}}}/{}",
                    relative.to_string_lossy().replace('\\', "/")
                )
            };
        }
    }
    path.display().to_string()
}

fn expand_portable_path(value: &str) -> Option<PathBuf> {
    if let Some(rest) = value.strip_prefix('{') {
        let (name, suffix) = rest.split_once('}')?;
        let root = portable_roots()
            .into_iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))?
            .1;
        let relative = suffix
            .strip_prefix('/')
            .or_else(|| suffix.strip_prefix('\\'))
            .unwrap_or(suffix);
        let path = if relative.is_empty() {
            crate::safe_path::resolve_root(&root).ok()?
        } else {
            crate::safe_path::join(&root, relative).ok()?
        };
        return Some(crate::safe_path::strip_verbatim(path));
    }
    let absolute = PathBuf::from(value);
    crate::safe_path::validate_absolute(&absolute).ok()?;
    Some(absolute)
}
fn normalized_path(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_lowercase()
}
fn path_is_within(path: &Path, root: &Path) -> bool {
    crate::safe_path::within(path, root)
}

fn known_emulator_name(name: &str) -> bool {
    [
        "Goldberg SteamEmu Saves",
        "GSE Saves",
        "SmartSteamEmu",
        "SteamEmu",
        "CODEX",
        "EMPRESS",
        "RUNE",
        "FLT",
        "TENOKE",
        "SKIDROW",
        "OnlineFix",
        "0xdeadc0de",
    ]
    .iter()
    .any(|known| known.eq_ignore_ascii_case(name))
}

fn allowed_save_destination(path: &Path) -> bool {
    if crate::safe_path::validate_absolute(path).is_err() {
        return false;
    }
    for (name, root) in known_roots() {
        if name == "SavedGames" && path_is_within(path, &root) {
            return true;
        }
        if name == "Documents"
            && ["My Games", "SavedGames"]
                .iter()
                .any(|suffix| path_is_within(path, &root.join(suffix)))
        {
            return true;
        }
    }
    if crate::luatools::resolve_steam_path(None)
        .is_some_and(|root| path_is_within(path, &root.join("userdata")))
    {
        return true;
    }

    if let Some(user) = env_path("USERPROFILE") {
        for root in [
            user.join("Saved Games"),
            user.join("Documents").join("My Games"),
            user.join("Documents").join("SavedGames"),
        ] {
            if path_is_within(path, &root) {
                return true;
            }
        }
    }
    if let Some(one_drive) = env_path("OneDrive") {
        if path_is_within(path, &one_drive.join("Documents").join("My Games")) {
            return true;
        }
    }
    if let Some(roaming) = env_path("APPDATA") {
        if let Ok(relative) = path.strip_prefix(&roaming) {
            let first = relative
                .components()
                .next()
                .and_then(|part| part.as_os_str().to_str());
            if first.is_some_and(known_emulator_name)
                || path_is_within(path, &roaming.join("Godot").join("app_userdata"))
            {
                return true;
            }
        }
    }
    if let Some(local) = env_path("LOCALAPPDATA") {
        if let Ok(relative) = path.strip_prefix(&local) {
            let first = relative
                .components()
                .next()
                .and_then(|part| part.as_os_str().to_str());
            if first.is_some_and(known_emulator_name) {
                return true;
            }
            let parts = relative
                .components()
                .filter_map(|part| part.as_os_str().to_str())
                .collect::<Vec<_>>();
            if parts.windows(2).any(|pair| {
                pair[0].eq_ignore_ascii_case("Saved")
                    && ["SaveGames", "SaveGame", "Saves"]
                        .iter()
                        .any(|name| name.eq_ignore_ascii_case(pair[1]))
            }) {
                return true;
            }
        }
        if let Some(app_data) = local.parent() {
            if path_is_within(path, &app_data.join("LocalLow")) {
                return true;
            }
        }
    }
    if let Some(public) = env_path("PUBLIC") {
        if path_is_within(path, &public.join("Documents")) {
            return true;
        }
    }
    if let Some(program_data) = env_path("PROGRAMDATA") {
        if path_is_within(path, &program_data.join("Steam")) {
            return true;
        }
    }
    if let Some(program_files) = env_path("ProgramFiles(x86)") {
        if path_is_within(path, &program_files.join("Steam").join("userdata")) {
            return true;
        }
    }
    false
}

fn safe_folder_name(value: &OsStr, index: usize) -> String {
    let cleaned = value
        .to_string_lossy()
        .chars()
        .map(|character| match character {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            other => other,
        })
        .collect::<String>();
    let cleaned = cleaned.trim().trim_matches('.');
    format!(
        "{:02}_{}",
        index + 1,
        if cleaned.is_empty() { "Saves" } else { cleaned }
    )
}

#[cfg(test)]
fn copy_save_directory(source: &Path, target: &Path, logs: &mut Vec<String>) -> (u64, u64) {
    let mut copied = 0u64;
    let mut skipped = 0u64;
    let mut detailed_errors = 0usize;
    for entry in WalkDir::new(source)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| !ignored_save_entry(entry))
        .filter_map(Result::ok)
    {
        let Ok(relative) = entry.path().strip_prefix(source) else {
            continue;
        };
        let destination = target.join(relative);
        if entry.file_type().is_dir() {
            if fs::create_dir_all(&destination).is_err() {
                skipped += 1;
            }
        } else if entry.file_type().is_file() {
            if let Some(parent) = destination.parent() {
                let _ = fs::create_dir_all(parent);
            }
            match fs::copy(entry.path(), &destination) {
                Ok(_) => copied += 1,
                Err(error) => {
                    skipped += 1;
                    if error.kind() != std::io::ErrorKind::PermissionDenied && detailed_errors < 3 {
                        logs.push(format!("Файл пропущен {}: {error}", entry.path().display()));
                        detailed_errors += 1;
                    }
                }
            }
        }
    }
    (copied, skipped)
}

fn find_winrar() -> Option<PathBuf> {
    [env_path("ProgramFiles"), env_path("ProgramFiles(x86)")]
        .into_iter()
        .flatten()
        .map(|root| root.join("WinRAR").join("WinRAR.exe"))
        .find(|path| path.is_file())
}

fn create_zip(stage: &Path, destination: &Path) -> Result<(), String> {
    let file = File::create(destination)
        .map_err(|error| format!("Не удалось создать ZIP-архив: {error}"))?;
    let mut archive = zip::ZipWriter::new(file);
    let file_options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(0o644);
    let directory_options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .unix_permissions(0o755);
    for entry in WalkDir::new(stage).follow_links(false).into_iter() {
        let entry = entry.map_err(|e| format!("Не удалось прочитать состав архива: {e}"))?;
        let Ok(relative) = entry.path().strip_prefix(stage) else {
            continue;
        };
        if relative.as_os_str().is_empty() {
            continue;
        }
        let name = relative.to_string_lossy().replace('\\', "/");
        if entry.file_type().is_dir() {
            archive
                .add_directory(
                    format!("{}/", name.trim_end_matches('/')),
                    directory_options,
                )
                .map_err(|error| format!("Не удалось добавить папку в ZIP: {error}"))?;
        } else if entry.file_type().is_file() {
            archive
                .start_file(name, file_options)
                .map_err(|error| format!("Не удалось добавить файл в ZIP: {error}"))?;
            let mut source = File::open(entry.path()).map_err(|error| {
                format!("Не удалось прочитать {}: {error}", entry.path().display())
            })?;
            std::io::copy(&mut source, &mut archive)
                .map_err(|error| format!("Не удалось записать файл в ZIP: {error}"))?;
        }
    }
    archive
        .finish()
        .map(|_| ())
        .map_err(|error| format!("Не удалось завершить ZIP-архив: {error}"))
}

fn create_rar(stage: &Path, destination: &Path) -> Result<(), String> {
    let executable = find_winrar().ok_or_else(|| {
        "WinRAR не найден. Установите WinRAR или выберите формат ZIP.".to_string()
    })?;
    let source = stage.join("*");
    let mut command = crate::process_util::hidden_command(executable.to_string_lossy().as_ref());
    command.args([
        OsStr::new("a"),
        OsStr::new("-r"),
        OsStr::new("-ep1"),
        OsStr::new("-idq"),
        destination.as_os_str(),
        source.as_os_str(),
    ]);
    let output = command
        .output()
        .map_err(|error| format!("Не удалось запустить WinRAR: {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SaveOptions {
    #[serde(default)]
    manual: Vec<String>,
    #[serde(default)]
    excluded: Vec<String>,
}
fn save_options(app: &tauri::AppHandle) -> Result<SaveOptions, String> {
    crate::secure_state::get(app, "saveSources")?
        .map(|s| {
            serde_json::from_str(&s).map_err(|e| format!("Некорректные настройки сохранений: {e}"))
        })
        .unwrap_or_else(|| Ok(SaveOptions::default()))
}
fn allowed_with_options(path: &Path, options: &SaveOptions) -> bool {
    allowed_save_destination(path)
        || options
            .manual
            .iter()
            .any(|root| path_is_within(path, Path::new(root)))
}
fn scan_save_locations_with_options(app: &tauri::AppHandle) -> Result<Vec<SaveLocation>, String> {
    let options = save_options(app)?;
    let mut candidates = collect_candidates();
    for path in &options.manual {
        let path = PathBuf::from(path);
        add_candidate(
            &mut candidates,
            path.clone(),
            path.file_name().unwrap_or_default().to_string_lossy(),
            "Добавлено вручную",
        );
    }
    let active: Vec<&SaveCandidate> = candidates
        .values()
        .filter(|candidate| {
            !options
                .excluded
                .iter()
                .any(|p| normalized_path(Path::new(p)) == normalized_path(&candidate.path))
        })
        .collect();
    // Многопоточный подсчёт размеров всех найденных папок сохранений
    let locations = crate::http_pool::parallel_map(&active, 8, |candidate| {
        let (file_count, total_bytes, modified_unix) = directory_stats(&candidate.path);
        SaveLocation {
            id: format!("save-{:x}", stable_hash(&candidate.path)),
            label: candidate.label.clone(),
            category: candidate.category.clone(),
            path: candidate.path.display().to_string(),
            file_count,
            total_bytes,
            modified_unix,
        }
    });
    Ok(locations)
}
#[tauri::command]
pub async fn save_add_location(app: tauri::AppHandle) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(path) = crate::native_dialog::pick_folder("Добавить папку сохранений", 0)?
        else {
            return Ok(None);
        };
        let canonical = crate::safe_path::root(Path::new(&path))?;
        if canonical.parent().is_none() {
            return Err("Нельзя добавлять весь диск".into());
        }
        let mut options = save_options(&app)?;
        let path = canonical.display().to_string();
        if !options.manual.contains(&path) {
            options.manual.push(path.clone());
        }
        options
            .excluded
            .retain(|p| normalized_path(Path::new(p)) != normalized_path(&canonical));
        crate::secure_state::set(
            &app,
            "saveSources",
            &serde_json::to_string(&options).map_err(|e| e.to_string())?,
        )?;
        Ok(Some(path))
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub async fn save_exclude_location(
    app: tauri::AppHandle,
    path: String,
    reset: bool,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut options = save_options(&app)?;
        if reset {
            options.excluded.clear();
        } else {
            crate::safe_path::validate_absolute(Path::new(&path))?;
            if !options.excluded.contains(&path) {
                options.excluded.push(path);
            }
        }
        crate::secure_state::set(
            &app,
            "saveSources",
            &serde_json::to_string(&options).map_err(|e| e.to_string())?,
        )
    })
    .await
    .map_err(|e| e.to_string())?
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavePreview {
    files: Vec<String>,
    file_count: u64,
    total_bytes: u64,
    skipped: Vec<String>,
    truncated: bool,
}
fn source_preview(paths: &[String]) -> SavePreview {
    let mut preview = SavePreview {
        files: vec![],
        file_count: 0,
        total_bytes: 0,
        skipped: vec![],
        truncated: false,
    };
    for source in paths {
        let source = Path::new(source);
        for entry in WalkDir::new(source)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| !ignored_save_entry(e))
        {
            match entry {
                Ok(entry) if entry.file_type().is_file() => {
                    if let Err(e) = crate::safe_path::child(source, entry.path()) {
                        preview.skipped.push(e);
                        continue;
                    }
                    match entry.metadata() {
                        Ok(meta) => {
                            preview.file_count += 1;
                            preview.total_bytes += meta.len();
                            if preview.files.len() < 5000 {
                                preview.files.push(entry.path().display().to_string());
                            } else {
                                preview.truncated = true;
                            }
                        }
                        Err(e) => preview.skipped.push(e.to_string()),
                    }
                }
                Ok(entry) if entry.file_type().is_symlink() => preview
                    .skipped
                    .push(format!("Ссылка пропущена: {}", entry.path().display())),
                Err(e) => preview.skipped.push(e.to_string()),
                _ => {}
            }
        }
    }
    preview
}
#[tauri::command]
pub async fn preview_save_backup(paths: Vec<String>) -> Result<SavePreview, String> {
    tauri::async_runtime::spawn_blocking(move || {
        save_safety::validate_sources(&paths)?;
        Ok(source_preview(&paths))
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub async fn create_save_archive(
    app: tauri::AppHandle,
    paths: Vec<String>,
    destination: String,
    format: String,
) -> SaveArchiveResult {
    let mut resources = paths.iter().map(PathBuf::from).collect::<Vec<_>>();
    resources.push(PathBuf::from(&destination));
    match tauri::async_runtime::spawn_blocking(move || {
        crate::jobs::run(&resources, "Архив сохранений", || {
            create_save_archive_blocking(&app, paths, destination, format)
        })
    })
    .await
    {
        Ok(Ok(result)) => result,
        Ok(Err(e)) => SaveArchiveResult::error(e, vec![]),
        Err(e) => SaveArchiveResult::error(e.to_string(), vec![]),
    }
}
fn create_save_archive_blocking(
    app: &tauri::AppHandle,
    paths: Vec<String>,
    destination: String,
    format: String,
) -> SaveArchiveResult {
    let result = (|| -> Result<SaveArchiveResult, String> {
        save_safety::validate_sources(&paths)?;
        let options = save_options(app)?;
        let format = match format.as_str() {
            "zip" => "zip",
            "rar" => "rar",
            _ => return Err("Неизвестный формат архива".into()),
        };
        let mut destination = PathBuf::from(destination);
        destination.set_extension(format);
        crate::safe_path::validate_absolute(&destination)?;
        let parent = destination.parent().ok_or("Некорректный путь архива")?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let destination = crate::safe_path::child(parent, &destination)?;
        let stage = tempfile::tempdir().map_err(|e| e.to_string())?;
        let mut manifest = SaveManifest {
            schema_version: 1,
            created_unix: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            items: vec![],
        };
        let mut logs = Vec::new();
        let mut copied = 0;
        for (index, raw) in paths.iter().enumerate() {
            let source = PathBuf::from(raw);
            if !allowed_with_options(&source, &options) {
                return Err(format!(
                    "Папка не разрешена. Добавьте её вручную: {}",
                    source.display()
                ));
            }
            crate::safe_path::root(&source)?;
            if path_is_within(&destination, &source) {
                return Err("Нельзя сохранять архив внутри его источника".into());
            }
            let folder = safe_folder_name(
                source.file_name().unwrap_or_else(|| OsStr::new("Saves")),
                index,
            );
            let target = stage.path().join(&folder);
            fs::create_dir_all(&target).map_err(|e| e.to_string())?;
            for entry in WalkDir::new(&source)
                .follow_links(false)
                .into_iter()
                .filter_entry(|e| !ignored_save_entry(e))
            {
                let entry = entry.map_err(|e| format!("Архив не заменён: {e}"))?;
                if entry.path() == source {
                    continue;
                }
                let rel = entry
                    .path()
                    .strip_prefix(&source)
                    .map_err(|e| e.to_string())?;
                crate::safe_path::child(&source, entry.path())?;
                let dest = crate::safe_path::join(&target, &rel.to_string_lossy())?;
                let metadata = fs::symlink_metadata(entry.path()).map_err(|e| e.to_string())?;
                if crate::safe_path::is_link(&metadata) {
                    return Err(format!("Ссылка в источнике: {}", entry.path().display()));
                }
                if metadata.is_dir() {
                    fs::create_dir_all(dest).map_err(|e| e.to_string())?;
                } else if metadata.is_file() {
                    crate::durable::copy(entry.path(), &dest)?;
                    copied += 1;
                } else {
                    return Err("Специальный файл в папке сохранений".into());
                }
            }
            manifest.items.push(SaveManifestItem {
                folder,
                target: portable_path(&source),
            });
        }
        if copied == 0 {
            return Err("Файлы сохранений не найдены".into());
        }
        fs::write(
            stage.path().join(SAVE_MANIFEST_NAME),
            serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        let output = tempfile::Builder::new()
            .prefix(".eclipse-save-")
            .suffix(&format!(".{format}"))
            .tempfile_in(parent)
            .map_err(|e| e.to_string())?;
        // Закрываем временный дескриптор до удаления и переименования, исключая delete-pending на Windows
        let output_path = output.path().to_path_buf();
        let _output_cleanup = output.into_temp_path();
        if format == "rar" {
            fs::remove_file(&output_path).map_err(|e| e.to_string())?;
            create_rar(stage.path(), &output_path)?;
        } else {
            create_zip(stage.path(), &output_path)?;
        }
        let verify = tempfile::tempdir().map_err(|e| e.to_string())?;
        crate::archive_policy::extract(&output_path, verify.path(), None)?;
        // Проверяем не только байты, но и допустимость собственного плана восстановления.
        restore_plan(verify.path(), &options)?;
        for entry in WalkDir::new(stage.path()) {
            let entry = entry.map_err(|e| e.to_string())?;
            if entry.file_type().is_file() {
                let other = verify.path().join(
                    entry
                        .path()
                        .strip_prefix(stage.path())
                        .map_err(|e| e.to_string())?,
                );
                if crate::durable::hash_file(entry.path())? != crate::durable::hash_file(&other)? {
                    return Err(
                        "Архив не прошёл проверку содержимого; прежний архив сохранён".into(),
                    );
                }
            }
        }
        File::open(&output_path)
            .and_then(|f| f.sync_all())
            .map_err(|e| e.to_string())?;
        crate::durable::replace(&output_path, &destination)?;
        logs.push(format!("Проверено файлов: {copied}"));
        logs.push("SHA-256 содержимого архива совпадает с подготовленной копией".into());
        Ok(SaveArchiveResult {
            success: true,
            status: "success".into(),
            skipped: vec![],
            copied_files: copied,
            backup_path: None,
            message: format!("Архив создан и проверен: {}", destination.display()),
            logs,
            archive_path: Some(destination.display().to_string()),
        })
    })();
    result.unwrap_or_else(|e| {
        SaveArchiveResult::error(
            e,
            vec!["Предыдущий архив не удалён; исходные сохранения не изменялись".into()],
        )
    })
}

fn remap_legacy_path(value: &str) -> Option<PathBuf> {
    let original = PathBuf::from(value);
    if allowed_save_destination(&original) {
        return Some(original);
    }
    let normalized = value.replace('/', "\\");
    let mappings = [
        ("\\AppData\\Roaming\\", "APPDATA"),
        ("\\AppData\\Local\\", "LOCALAPPDATA"),
        ("\\Documents\\My Games\\", "USERPROFILE"),
        ("\\Documents\\SavedGames\\", "USERPROFILE"),
        ("\\Saved Games\\", "USERPROFILE"),
    ];
    for (marker, env) in mappings {
        let lower = normalized.to_lowercase();
        let marker_lower = marker.to_lowercase();
        let Some(position) = lower.find(&marker_lower) else {
            continue;
        };
        let suffix = &normalized[position + marker.len()..];
        let base = env_path(env)?;
        let target = match marker {
            "\\Documents\\My Games\\" => base.join("Documents").join("My Games").join(suffix),
            "\\Documents\\SavedGames\\" => base.join("Documents").join("SavedGames").join(suffix),
            "\\Saved Games\\" => base.join("Saved Games").join(suffix),
            _ => base.join(suffix),
        };
        if allowed_save_destination(&target) {
            return Some(target);
        }
    }
    let local_low_marker = "\\AppData\\LocalLow\\";
    let lower = normalized.to_lowercase();
    if let Some(position) = lower.find(&local_low_marker.to_lowercase()) {
        let suffix = &normalized[position + local_low_marker.len()..];
        if let Some(local) = env_path("LOCALAPPDATA") {
            if let Some(app_data) = local.parent() {
                let target = app_data.join("LocalLow").join(suffix);
                if allowed_save_destination(&target) {
                    return Some(target);
                }
            }
        }
    }
    None
}

fn load_restore_manifest(stage: &Path) -> Result<Vec<SaveManifestItem>, String> {
    let json_path = stage.join(SAVE_MANIFEST_NAME);
    if json_path.is_file() {
        let data = fs::read(&json_path)
            .map_err(|error| format!("Не удалось прочитать карту сохранений: {error}"))?;
        let manifest: SaveManifest = serde_json::from_slice(&data)
            .map_err(|error| format!("Карта сохранений повреждена: {error}"))?;
        if manifest.schema_version != 1 || manifest.items.is_empty() || manifest.items.len() > 256 {
            return Err("Версия или содержимое карты сохранений не поддерживается".into());
        }
        validate_manifest_items(&manifest.items)?;
        return Ok(manifest.items);
    }

    let legacy = fs::read_to_string(stage.join("backup-info.txt")).map_err(|_| {
        "Это не архив Crocodile Gena Studio: карта исходных папок не найдена".to_string()
    })?;
    let items = legacy
        .lines()
        .filter_map(|line| line.split_once(" = "))
        .map(|(folder, target)| SaveManifestItem {
            folder: folder.trim().to_string(),
            target: target.trim().to_string(),
        })
        .collect::<Vec<_>>();
    if items.is_empty() || items.len() > 256 {
        Err("В старом архиве не найдены сведения об исходных папках".into())
    } else {
        validate_manifest_items(&items)?;
        Ok(items)
    }
}

fn valid_manifest_folder(value: &str) -> bool {
    crate::safe_path::validate_component(value).is_ok()
        && !value.eq_ignore_ascii_case(SAVE_MANIFEST_NAME)
        && !value.eq_ignore_ascii_case("backup-info.txt")
}
fn validate_manifest_items(items: &[SaveManifestItem]) -> Result<(), String> {
    let mut seen = std::collections::BTreeSet::new();
    for item in items {
        if !valid_manifest_folder(&item.folder)
            || !seen.insert(item.folder.to_lowercase())
            || item.target.len() > 32_000
        {
            return Err("Небезопасная или повторяющаяся запись манифеста сохранений".into());
        }
    }
    Ok(())
}

struct RestorePlan {
    source: PathBuf,
    target: PathBuf,
    folder: String,
}
fn restore_plan(stage: &Path, options: &SaveOptions) -> Result<Vec<RestorePlan>, String> {
    let items = load_restore_manifest(stage)?;
    validate_manifest_items(&items)?;
    let mut plan: Vec<RestorePlan> = Vec::new();
    for item in items {
        let source = crate::safe_path::join(stage, &item.folder)?;
        if !source.is_dir() {
            return Err(format!("Папка отсутствует в архиве: {}", item.folder));
        }
        let target = expand_portable_path(&item.target)
            .filter(|p| allowed_with_options(p, options))
            .or_else(|| remap_legacy_path(&item.target))
            .ok_or_else(|| format!("Неразрешённый путь в манифесте: {}", item.target))?;
        if plan.iter().any(|p| {
            path_is_within(&target, &p.target)
                || path_is_within(&p.target, &target)
                || normalized_path(&target) == normalized_path(&p.target)
        }) {
            return Err("Пересекающиеся назначения в манифесте".into());
        }
        for entry in WalkDir::new(&source).follow_links(false) {
            let entry = entry.map_err(|e| e.to_string())?;
            if entry.path() != source {
                crate::safe_path::child(&source, entry.path())?;
            }
        }
        plan.push(RestorePlan {
            source,
            target,
            folder: item.folder,
        });
    }
    Ok(plan)
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Rollback {
    version: u32,
    applied: bool,
    files: Vec<RollbackFile>,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RollbackFile {
    root: String,
    relative: String,
    backup: Option<String>,
    original_hash: Option<String>,
    installed_hash: String,
}
fn rollback_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    use tauri::Manager;
    let base = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    fs::create_dir_all(&base).map_err(|e| e.to_string())?;
    crate::safe_path::join(&base, "save-rollback")
}
fn make_target(root: &Path, relative: &str) -> Result<PathBuf, String> {
    crate::safe_path::relative(relative)?;
    crate::safe_path::validate_absolute(root)?;
    if !root.exists() {
        let mut existing = root;
        while !existing.exists() {
            existing = existing.parent().ok_or("Не найден корень назначения")?;
        }
        let path = crate::safe_path::child(existing, root)?;
        fs::create_dir_all(&path).map_err(|e| e.to_string())?;
    }
    crate::safe_path::join(root, relative)
}
#[tauri::command]
pub async fn inspect_save_archive(
    app: tauri::AppHandle,
    archive: String,
) -> Result<SavePreview, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let stage = tempfile::tempdir().map_err(|e| e.to_string())?;
        crate::archive_policy::extract(Path::new(&archive), stage.path(), None)?;
        let plan = restore_plan(stage.path(), &save_options(&app)?)?;
        let mut preview = source_preview(
            &plan
                .iter()
                .map(|p| p.source.display().to_string())
                .collect::<Vec<_>>(),
        );
        preview.files = plan
            .iter()
            .map(|p| format!("{} → {}", p.folder, p.target.display()))
            .collect();
        Ok(preview)
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub async fn restore_save_archive(app: tauri::AppHandle, archive: String) -> SaveArchiveResult {
    match tauri::async_runtime::spawn_blocking(move || restore_save_archive_blocking(&app, archive))
        .await
    {
        Ok(result) => result,
        Err(e) => SaveArchiveResult::error(e.to_string(), vec![]),
    }
}
fn restore_save_archive_blocking(app: &tauri::AppHandle, archive: String) -> SaveArchiveResult {
    let result = (|| -> Result<SaveArchiveResult, String> {
        let stage = tempfile::tempdir().map_err(|e| e.to_string())?;
        crate::archive_policy::extract(Path::new(&archive), stage.path(), None)?;
        let plan = restore_plan(stage.path(), &save_options(app)?)?;
        let backup = rollback_dir(app)?;
        let mut resources = plan.iter().map(|p| p.target.clone()).collect::<Vec<_>>();
        resources.push(backup.clone());
        resources.push(PathBuf::from(&archive));
        crate::jobs::run(
            &resources,
            "Восстановление сохранений",
            || -> Result<SaveArchiveResult, String> {
                if backup.exists() {
                    return Err("Есть резервная копия предыдущего восстановления. Сначала верните прежнее состояние или явно удалите резервную копию.".into());
                }
                let parent = backup.parent().ok_or("Не найдена папка данных")?;
                let backup_stage = tempfile::Builder::new()
                    .prefix(".save-rollback-")
                    .tempdir_in(parent)
                    .map_err(|e| e.to_string())?;
                let mut snapshot = Rollback {
                    version: 1,
                    applied: false,
                    files: vec![],
                };
                let mut copies = Vec::new();
                // Сначала защищаем все оригиналы. До фиксации снимка ни один файл не меняется
                for item in &plan {
                    for entry in WalkDir::new(&item.source).follow_links(false) {
                        let entry = entry.map_err(|e| e.to_string())?;
                        if !entry.file_type().is_file() {
                            continue;
                        }
                        let relative = entry
                            .path()
                            .strip_prefix(&item.source)
                            .map_err(|e| e.to_string())?
                            .to_string_lossy()
                            .replace('\\', "/");
                        let target = make_target(&item.target, &relative)?;
                        let (saved, original_hash) = if target.exists() {
                            if !target.is_file() {
                                return Err("Файл назначения заменён каталогом".into());
                            }
                            let saved = format!("originals/{}/{}", item.folder, relative);
                            let saved_path = crate::safe_path::join(backup_stage.path(), &saved)?;
                            crate::durable::copy(&target, &saved_path)?;
                            (Some(saved), Some(crate::durable::hash_file(&saved_path)?))
                        } else {
                            (None, None)
                        };
                        snapshot.files.push(RollbackFile {
                            root: item.target.display().to_string(),
                            relative,
                            backup: saved,
                            original_hash,
                            installed_hash: crate::durable::hash_file(entry.path())?,
                        });
                        copies.push((entry.path().to_path_buf(), target));
                    }
                }
                if copies.is_empty() {
                    return Err("В архиве нет файлов сохранений".into());
                }
                crate::durable::write(
                    &backup_stage.path().join("rollback.dpapi"),
                    &crate::secure_state::crypt(
                        &serde_json::to_vec_pretty(&snapshot).map_err(|e| e.to_string())?,
                        true,
                    )?,
                )?;
                fs::rename(backup_stage.path(), &backup)
                    .map_err(|e| format!("Не удалось зафиксировать резервную копию: {e}"))?;
                let mut copied = 0;
                let mut skipped = Vec::new();
                if copies.len() != snapshot.files.len() {
                    return Err("Несогласованный план восстановления".into());
                }
                for ((source, target), file) in copies.into_iter().zip(snapshot.files.iter()) {
                    let root = file.root.clone();
                    let checked = crate::safe_path::child(Path::new(&root), &target)
                        .and_then(|target| crate::durable::copy(&source, &target));
                    match checked {
                        Ok(()) => copied += 1,
                        Err(e) => skipped.push(format!("{}: {e}", target.display())),
                    }
                }
                let success = skipped.is_empty();
                let status = if success {
                    "success"
                } else if copied > 0 {
                    "partial"
                } else {
                    "failed"
                };
                Ok(SaveArchiveResult {
                    success,
                    status: status.into(),
                    skipped: skipped.clone(),
                    copied_files: copied,
                    backup_path: Some(backup.display().to_string()),
                    message: if success {
                        format!("Восстановлено и проверено файлов: {copied}")
                    } else {
                        format!("Выполнено частично: восстановлено {copied}, пропущено {}. Доступен возврат прежнего состояния.", skipped.len())
                    },
                    logs: skipped,
                    archive_path: Some(archive.clone()),
                })
            },
        )?
    })();
    result.unwrap_or_else(|e| SaveArchiveResult::error(e, vec![]))
}
#[tauri::command]
pub async fn save_undo_restore(app: tauri::AppHandle) -> SaveArchiveResult {
    let result =
        tauri::async_runtime::spawn_blocking(move || -> Result<SaveArchiveResult, String> {
            let backup = rollback_dir(&app)?;
            let file = crate::safe_path::join(&backup, "rollback.dpapi")?;
            let mut snapshot: Rollback = serde_json::from_slice(&crate::secure_state::crypt(
                &fs::read(file).map_err(|e| e.to_string())?,
                false,
            )?)
            .map_err(|e| e.to_string())?;
            if snapshot.version != 1 || snapshot.applied || snapshot.files.len() > MAX_RESTORE_FILES
            {
                return Err("Снимок не поддерживается или уже применён".into());
            }
            let options = save_options(&app)?;
            let mut resources = vec![backup.clone()];
            // Проверяем все записи и хеши до первого изменения
            for item in &snapshot.files {
                let root = Path::new(&item.root);
                if !allowed_with_options(root, &options) {
                    return Err("Неразрешённый путь в снимке отката".into());
                }
                crate::safe_path::relative(&item.relative)?;
                resources.push(root.to_path_buf());
                if let Some(saved) = &item.backup {
                    let path = crate::safe_path::join(&backup, saved)?;
                    if Some(crate::durable::hash_file(&path)?) != item.original_hash {
                        return Err("Повреждён оригинал в снимке отката".into());
                    }
                }
            }
            crate::jobs::run(
                &resources,
                "Вернуть сохранения как было",
                || -> Result<SaveArchiveResult, String> {
                    let mut skipped = Vec::new();
                    let mut copied = 0;
                    for (index, item) in snapshot.files.iter().enumerate() {
                        let result = (|| -> Result<(), String> {
                            let target = make_target(Path::new(&item.root), &item.relative)?;
                            save_safety::capture_before_undo(&backup, index, &target)?;
                            if let Some(saved) = &item.backup {
                                crate::durable::copy(
                                    &crate::safe_path::join(&backup, saved)?,
                                    &target,
                                )
                            } else if target.exists() {
                                if crate::durable::hash_file(&target)? != item.installed_hash {
                                    Err("Файл изменился после восстановления; удаление пропущено"
                                        .into())
                                } else {
                                    fs::remove_file(&target).map_err(|e| e.to_string())
                                }
                            } else {
                                Ok(())
                            }
                        })();
                        match result {
                            Ok(()) => copied += 1,
                            Err(e) => skipped.push(format!("{}/{}: {e}", item.root, item.relative)),
                        }
                    }
                    let success = skipped.is_empty();
                    if success {
                        snapshot.applied = true;
                        crate::durable::write(
                            &backup.join("rollback.dpapi"),
                            &crate::secure_state::crypt(
                                &serde_json::to_vec_pretty(&snapshot).map_err(|e| e.to_string())?,
                                true,
                            )?,
                        )?;
                    }
                    Ok(SaveArchiveResult {
                        success,
                        status: if success { "success" } else { "partial" }.into(),
                        skipped: skipped.clone(),
                        copied_files: copied,
                        backup_path: Some(backup.display().to_string()),
                        message: if success {
                            "Предыдущее состояние файлов возвращено и проверено".into()
                        } else {
                            "Возврат выполнен частично; резервная копия сохранена".into()
                        },
                        logs: skipped,
                        archive_path: None,
                    })
                },
            )?
        })
        .await;
    match result {
        Ok(Ok(result)) => result,
        Ok(Err(e)) => SaveArchiveResult::error(e, vec![]),
        Err(e) => SaveArchiveResult::error(e.to_string(), vec![]),
    }
}
#[tauri::command]
pub async fn save_discard_restore_backup(
    app: tauri::AppHandle,
    confirmed: bool,
) -> Result<(), String> {
    if !confirmed {
        return Err("Требуется явное подтверждение удаления резервной копии".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let backup = rollback_dir(&app)?;
        crate::jobs::run(
            std::slice::from_ref(&backup),
            "Удалить резервную копию отката",
            || fs::remove_dir_all(&backup).map_err(|e| e.to_string()),
        )?
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_directory(label: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "cgs-save-test-{label}-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn calculates_save_directory_stats() {
        let directory = test_directory("stats");
        fs::create_dir_all(directory.join("slot1")).unwrap();
        fs::write(directory.join("slot1").join("save.dat"), b"12345").unwrap();
        fs::write(directory.join("profile.json"), b"1234567").unwrap();

        let (files, bytes, modified) = directory_stats(&directory);
        assert_eq!(files, 2);
        assert_eq!(bytes, 12);
        assert!(modified.is_some());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn excludes_service_caches_from_stats_and_backup() {
        let directory = test_directory("cache-filter");
        let source = directory.join("Game");
        let target = directory.join("Backup");
        let cache = source.join("PlatformProcess").join("component_crx_cache");
        fs::create_dir_all(source.join("Saves")).unwrap();
        fs::create_dir_all(&cache).unwrap();
        fs::write(source.join("Saves").join("slot.sav"), b"progress").unwrap();
        fs::write(cache.join("service-cache.bin"), b"not a save").unwrap();

        let (files, bytes, _) = directory_stats(&source);
        assert_eq!(files, 1);
        assert_eq!(bytes, 8);
        let mut logs = Vec::new();
        let (copied, skipped) = copy_save_directory(&source, &target, &mut logs);
        assert_eq!(copied, 1);
        assert_eq!(skipped, 0);
        assert!(target.join("Saves").join("slot.sav").is_file());
        assert!(!target.join("PlatformProcess").exists());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn creates_zip_archive_from_staging_directory() {
        let directory = test_directory("zip");
        let stage = directory.join("stage");
        let archive = directory.join("saves.zip");
        fs::create_dir_all(stage.join("Game")).unwrap();
        fs::write(stage.join("Game").join("save.dat"), b"game progress").unwrap();

        create_zip(&stage, &archive).unwrap();
        assert!(archive.is_file());
        assert!(fs::metadata(&archive).unwrap().len() > 0);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn portable_paths_follow_the_current_windows_profile() {
        let local = env_path("LOCALAPPDATA").unwrap();
        let original = local.join("ExampleGame").join("Saved").join("SaveGames");
        let encoded = portable_path(&original);
        assert!(encoded.starts_with("{LOCALAPPDATA}"));
        assert_eq!(expand_portable_path(&encoded).unwrap(), original);
    }

    #[test]
    fn restore_targets_are_checked_before_creation() {
        let directory = test_directory("restore-safe-target");
        let target = directory.join("New/Game");
        assert!(make_target(&target, "../outside.sav").is_err());
        assert!(!directory.join("outside.sav").exists());
        let path = make_target(&target, "slot/save.dat").unwrap();
        assert!(path.starts_with(fs::canonicalize(&directory).unwrap()));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn shared_library_names_are_not_game_saves() {
        let keys = build_game_match_keys("Titanfall 2", Some(Path::new("Games")));
        assert!(dir_name_matches_game("Titanfall2", &keys));
        assert!(build_game_match_keys("Games", None).is_empty());
        for folder in ["Epic Games", "My games", "keen games", "Saved Games"] {
            assert!(!dir_name_matches_game(folder, &keys));
        }
        assert!(ignored_save_directory_name(OsStr::new(
            "Crocodile Gena Backups"
        )));
        assert!(ignored_save_directory_name(OsStr::new(
            "Eclipse Studio Backups"
        )));
    }

    #[test]
    fn game_save_name_matching_and_rotation_work() {
        let keys = build_game_match_keys("Ghost of Tsushima DIRECTOR'S CUT", None);
        assert!(dir_name_matches_game("Ghost of Tsushima", &keys));
        assert!(dir_name_matches_game("GhostOfTsushima", &keys));
        assert!(!dir_name_matches_game("DREADMOOR", &keys));
        assert!(!dir_name_matches_game("Saves", &keys));

        let doom_keys = build_game_match_keys("DOOM The Dark Ages", None);
        assert!(dir_name_matches_game("DOOMTheDarkAges", &doom_keys));

        let dir = test_directory("backup-rotation");
        for i in 0..7 {
            let file = dir.join(format!("Game_2026-12-13_00-00-0{i}.zip"));
            fs::write(&file, format!("zip-{i}")).unwrap();
        }
        prune_old_backups(&dir, 5);
        let remaining: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().and_then(OsStr::to_str) == Some("zip"))
            .collect();
        assert_eq!(remaining.len(), 5);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_system_vendors_and_unwraps_publisher_game_dirs() {
        assert!(is_non_game_vendor_or_app(OsStr::new("Microsoft")));
        assert!(is_non_game_vendor_or_app(OsStr::new("AMD")));
        assert!(is_non_game_vendor_or_app(OsStr::new("Unity")));
        assert!(is_non_game_vendor_or_app(OsStr::new("CrashReportClient")));
        assert!(is_non_game_vendor_or_app(OsStr::new("Virtual Machines")));
        assert!(is_non_game_vendor_or_app(OsStr::new(
            "Eclipse Studio Backups"
        )));
        assert!(is_non_game_vendor_or_app(OsStr::new(
            "Crocodile Gena Backups"
        )));
        assert!(!is_non_game_vendor_or_app(OsStr::new("id Software")));
        assert!(!is_non_game_vendor_or_app(OsStr::new("CD Projekt Red")));

        let root = test_directory("publisher-unwrap");
        // Издатель -> Игра
        let doom = root
            .join("id Software")
            .join("DOOMTheDarkAges")
            .join("base")
            .join("savegame");
        fs::create_dir_all(&doom).unwrap();
        fs::write(doom.join("slot0.sav"), b"doom-save").unwrap();
        // Игра напрямую со SteamID64, папкой Screenshots и дампом mdmp
        let got = root.join("Ghost of Tsushima DIRECTOR'S CUT");
        fs::create_dir_all(got.join("76561198972483165")).unwrap();
        fs::create_dir_all(got.join("Screenshots")).unwrap();
        fs::write(
            got.join("76561198972483165").join("manual_0000.sav"),
            b"got-save",
        )
        .unwrap();
        fs::write(got.join("Screenshots").join("shot.png"), b"png").unwrap();
        fs::write(got.join("crash.mdmp"), b"dump").unwrap();
        // Сторонняя папка программы с exe
        let app_dir = root.join("SomeRandomTool");
        fs::create_dir_all(&app_dir).unwrap();
        fs::write(app_dir.join("tool.exe"), b"mz").unwrap();
        fs::write(app_dir.join("config.json"), b"{}").unwrap();

        let mut candidates = BTreeMap::new();
        add_publisher_or_game_children(&mut candidates, &root, "Documents", true, &[]);
        let labels: Vec<String> = candidates.values().map(|c| c.label.clone()).collect();
        assert!(labels.contains(&"id Software / DOOMTheDarkAges".to_string()));
        assert!(labels.contains(&"Ghost of Tsushima DIRECTOR'S CUT".to_string()));
        assert!(!labels.iter().any(|l| l.contains("SomeRandomTool")));

        // Проверяем, что Screenshots и .mdmp исключены из статистики
        let (files, _, _) = directory_stats(&got);
        assert_eq!(files, 1);

        fs::remove_dir_all(root).unwrap();
    }
}

/// Нормализует имя игры или папки для сопоставления без учёта регистра и спецсимволов.
fn normalize_game_token(input: &str) -> String {
    input
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn strip_edition_suffixes(name: &str) -> String {
    let mut s = name.to_lowercase();
    for suffix in [
        "director's cut",
        "directors cut",
        "definitive edition",
        "complete edition",
        "enhanced edition",
        "game of the year edition",
        "goty edition",
        "goty",
        "remastered",
        "redux",
        "edition",
    ] {
        if let Some(idx) = s.find(suffix) {
            let trimmed = s[..idx].trim_end_matches(|c: char| !c.is_alphanumeric());
            if trimmed.len() >= 4 {
                s = trimmed.to_string();
            }
        }
    }
    s
}

/// Общие контейнеры папок, которые не являются названием конкретной игры.
fn shared_save_container(token: &str) -> bool {
    matches!(
        token,
        "games"
            | "mygames"
            | "savedgames"
            | "epicgames"
            | "keengames"
            | "steamapps"
            | "steamlibrary"
            | "common"
            | "documents"
            | "steam"
            | "userdata"
            | "win64"
            | "win32"
            | "binaries"
            | "bin"
            | "x64"
            | "x86"
            | "saves"
            | "savegames"
    )
}

fn build_game_match_keys(game_name: &str, game_dir: Option<&Path>) -> Vec<String> {
    let mut keys = Vec::new();
    let mut push = |raw: &str| {
        let norm = normalize_game_token(raw);
        if norm.len() >= 3 && !keys.contains(&norm) {
            keys.push(norm);
        }
        let stripped = normalize_game_token(&strip_edition_suffixes(raw));
        if stripped.len() >= 3 && !keys.contains(&stripped) {
            keys.push(stripped);
        }
    };

    push(game_name);

    if let Some(dir) = game_dir {
        if let Some(name) = dir.file_name().and_then(OsStr::to_str) {
            push(name);
        }
        // Определяем подпапку проекта Unreal Engine (например, FarFarWest/FarFarWest/Binaries/Win64)
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten().filter(|e| e.path().is_dir()) {
                let p = entry.path();
                if p.join("Binaries").join("Win64").is_dir() {
                    if let Some(sub) = p.file_name().and_then(OsStr::to_str) {
                        if !sub.eq_ignore_ascii_case("engine") {
                            push(sub);
                        }
                    }
                }
            }
        }
    }

    keys.retain(|key| !shared_save_container(key));
    keys
}

fn dir_name_matches_game(dir_name: &str, keys: &[String]) -> bool {
    let norm = normalize_game_token(dir_name);
    if norm.len() < 3 || shared_save_container(&norm) {
        return false;
    }
    for key in keys {
        if &norm == key {
            return true;
        }
        let min_len = norm.len().min(key.len());
        let max_len = norm.len().max(key.len());
        if min_len >= 5
            && min_len * 100 >= max_len * 55
            && (norm.contains(key.as_str()) || key.contains(norm.as_str()))
        {
            return true;
        }
    }
    false
}

fn prune_old_backups(dir: &Path, keep: usize) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut zips: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if p.is_file()
                && p.extension()
                    .and_then(OsStr::to_str)
                    .is_some_and(|x| x.eq_ignore_ascii_case("zip"))
            {
                let name = p.file_name()?.to_string_lossy().to_string();
                Some((name, p))
            } else {
                None
            }
        })
        .collect();
    if zips.len() <= keep {
        return;
    }
    zips.sort_by(|a, b| a.0.cmp(&b.0));
    let remove_count = zips.len() - keep;
    for (_, path) in zips.into_iter().take(remove_count) {
        let _ = fs::remove_file(path);
    }
}

/// Результат быстрого резервного копирования сохранений одной игры
#[derive(Debug, Clone)]
pub(crate) struct GameSaveBackupSummary {
    pub game_name: String,
    pub folder_count: usize,
    pub file_count: u64,
    pub archive_bytes: u64,
    pub archive_path: String,
    pub backup_dir: String,
}

/// Пытается прочитать Steam AppID из steam_appid.txt рядом с игрой
fn read_steam_appid_from_dir(game_dir: &Path) -> Option<u64> {
    let candidates = [
        game_dir.join("steam_appid.txt"),
        game_dir
            .join("Binaries")
            .join("Win64")
            .join("steam_appid.txt"),
    ];
    for p in candidates {
        if let Ok(text) = fs::read_to_string(&p) {
            let digits: String = text
                .trim()
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(id) = digits.parse::<u64>() {
                if id > 0 {
                    return Some(id);
                }
            }
        }
    }
    None
}

/// Ищет папки сохранений конкретной игры по AppID или нормализованному имени
pub(crate) fn find_game_save_dirs(
    game_name: &str,
    appid: Option<u64>,
    game_dir: Option<&Path>,
) -> Vec<PathBuf> {
    let mut found: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut push_dir = |path: PathBuf| {
        if !path.is_dir() {
            return;
        }
        let key = path.to_string_lossy().replace('/', "\\").to_lowercase();
        if found.contains_key(&key) {
            return;
        }
        let (files, _, _) = directory_stats(&path);
        if files > 0 {
            found.insert(key, path);
        }
    };

    let effective_appid = appid.or_else(|| game_dir.and_then(read_steam_appid_from_dir));

    // 1. Точные пути по Steam AppID (userdata и корни эмуляторов)
    if let Some(id) = effective_appid {
        let id_str = id.to_string();
        let mut steam_roots = Vec::new();
        if let Some(steam) = crate::luatools::resolve_steam_path(None) {
            steam_roots.push(steam);
        }
        if let Some(pf86) = env_path("ProgramFiles(x86)") {
            let fallback = pf86.join("Steam");
            if !steam_roots.iter().any(|p| p == &fallback) {
                steam_roots.push(fallback);
            }
        }
        for steam in steam_roots {
            let userdata = steam.join("userdata");
            if let Ok(users) = fs::read_dir(&userdata) {
                for user in users.flatten().filter(|e| e.path().is_dir()) {
                    let app_path = user.path().join(&id_str);
                    let remote = app_path.join("remote");
                    if remote.is_dir() && directory_stats(&remote).0 > 0 {
                        push_dir(remote);
                    } else if app_path.is_dir() && looks_like_game_save_dir(&app_path) {
                        push_dir(app_path);
                    }
                }
            }
        }

        let mut emu_roots = Vec::new();
        for env_key in ["APPDATA", "LOCALAPPDATA"] {
            if let Some(base) = env_path(env_key) {
                for name in [
                    "Goldberg SteamEmu Saves",
                    "GSE Saves",
                    "SmartSteamEmu",
                    "SteamEmu",
                    "CODEX",
                    "EMPRESS",
                    "RUNE",
                    "FLT",
                    "TENOKE",
                    "SKIDROW",
                    "OnlineFix",
                    "0xdeadc0de",
                ] {
                    emu_roots.push(base.join(name));
                }
            }
        }
        if let Some(public) = env_path("PUBLIC") {
            let docs = public.join("Documents");
            for rel in [
                "Steam\\CODEX",
                "Steam\\RUNE",
                "Steam\\FLT",
                "Steam\\TENOKE",
                "EMPRESS",
                "OnlineFix",
            ] {
                emu_roots.push(docs.join(rel));
            }
        }
        if let Some(pd) = env_path("PROGRAMDATA") {
            for rel in ["Steam\\RLD!", "Steam\\Player", "Steam\\CODEX"] {
                emu_roots.push(pd.join(rel));
            }
        }
        for root in emu_roots {
            push_dir(root.join(&id_str));
        }
    }

    // 2. Поиск по нормализованному названию игры в стандартных каталогах Windows
    let keys = build_game_match_keys(game_name, game_dir);
    if !keys.is_empty() {
        let mut scan_roots = Vec::new();
        if let Some(user) = env_path("USERPROFILE") {
            scan_roots.push(user.join("Saved Games"));
            scan_roots.push(user.join("Documents").join("My Games"));
            scan_roots.push(user.join("Documents").join("SavedGames"));
            scan_roots.push(user.join("Documents"));
        }
        if let Some(one_drive) = env_path("OneDrive") {
            scan_roots.push(one_drive.join("Documents").join("My Games"));
        }
        for root in scan_roots {
            if let Ok(entries) = fs::read_dir(&root) {
                for entry in entries.flatten().filter(|e| e.path().is_dir()) {
                    let name = entry.file_name();
                    if ignored_save_directory_name(&name) || is_non_game_vendor_or_app(&name) {
                        continue;
                    }
                    let entry_path = entry.path();
                    if let Some(s) = name.to_str() {
                        if dir_name_matches_game(s, &keys) {
                            push_dir(entry_path);
                            continue;
                        }
                    }
                    // Второй уровень: Издатель -> Игра (например, Saved Games\id Software\DOOMTheDarkAges)
                    if let Ok(sub_entries) = fs::read_dir(&entry_path) {
                        for sub in sub_entries.flatten().filter(|e| e.path().is_dir()) {
                            let sub_name = sub.file_name();
                            if ignored_save_directory_name(&sub_name)
                                || is_non_game_vendor_or_app(&sub_name)
                            {
                                continue;
                            }
                            if let Some(s) = sub_name.to_str() {
                                if dir_name_matches_game(s, &keys) {
                                    push_dir(sub.path());
                                }
                            }
                        }
                    }
                }
            }
        }

        if let Some(local) = env_path("LOCALAPPDATA") {
            let mut try_local_game_dir = |root: PathBuf| {
                let mut matched_sub = false;
                for suffix in [
                    ["Saved", "SaveGames"],
                    ["Saved", "SaveGame"],
                    ["Saved", "Saves"],
                ] {
                    let sub = root.join(suffix[0]).join(suffix[1]);
                    if sub.is_dir() {
                        push_dir(sub);
                        matched_sub = true;
                    }
                }
                if !matched_sub && looks_like_game_save_dir(&root) {
                    push_dir(root);
                }
            };

            if let Ok(entries) = fs::read_dir(&local) {
                for entry in entries.flatten().filter(|e| e.path().is_dir()) {
                    let name = entry.file_name();
                    if ignored_save_directory_name(&name) || is_non_game_vendor_or_app(&name) {
                        continue;
                    }
                    let entry_path = entry.path();
                    if let Some(s) = name.to_str() {
                        if dir_name_matches_game(s, &keys) {
                            try_local_game_dir(entry_path);
                            continue;
                        }
                    }
                    if let Ok(subs) = fs::read_dir(&entry_path) {
                        for sub in subs.flatten().filter(|e| e.path().is_dir()) {
                            let sub_name = sub.file_name();
                            if ignored_save_directory_name(&sub_name)
                                || is_non_game_vendor_or_app(&sub_name)
                            {
                                continue;
                            }
                            if let Some(s) = sub_name.to_str() {
                                if dir_name_matches_game(s, &keys) {
                                    try_local_game_dir(sub.path());
                                }
                            }
                        }
                    }
                }
            }
            if let Some(app_data) = local.parent() {
                let local_low = app_data.join("LocalLow");
                if let Ok(publishers) = fs::read_dir(&local_low) {
                    for pub_entry in publishers.flatten().filter(|e| e.path().is_dir()) {
                        let pub_name = pub_entry.file_name();
                        if ignored_save_directory_name(&pub_name)
                            || is_non_game_vendor_or_app(&pub_name)
                        {
                            continue;
                        }
                        if let Ok(games) = fs::read_dir(pub_entry.path()) {
                            for g_entry in games.flatten().filter(|e| e.path().is_dir()) {
                                let g_name = g_entry.file_name();
                                if ignored_save_directory_name(&g_name)
                                    || is_non_game_vendor_or_app(&g_name)
                                {
                                    continue;
                                }
                                if let Some(s) = g_name.to_str() {
                                    if dir_name_matches_game(s, &keys)
                                        && looks_like_game_save_dir(&g_entry.path())
                                    {
                                        push_dir(g_entry.path());
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        if let Some(roaming) = env_path("APPDATA") {
            let godot = roaming.join("Godot").join("app_userdata");
            if let Ok(entries) = fs::read_dir(&godot) {
                for entry in entries.flatten().filter(|e| e.path().is_dir()) {
                    if let Some(s) = entry.file_name().to_str() {
                        if dir_name_matches_game(s, &keys) {
                            push_dir(entry.path());
                        }
                    }
                }
            }
            if let Ok(entries) = fs::read_dir(&roaming) {
                for entry in entries.flatten().filter(|e| e.path().is_dir()) {
                    let name = entry.file_name();
                    if ignored_save_directory_name(&name) || is_non_game_vendor_or_app(&name) {
                        continue;
                    }
                    let entry_path = entry.path();
                    if let Some(s) = name.to_str() {
                        if dir_name_matches_game(s, &keys) && looks_like_game_save_dir(&entry_path)
                        {
                            push_dir(entry_path);
                            continue;
                        }
                    }
                    if let Ok(subs) = fs::read_dir(&entry_path) {
                        for sub in subs.flatten().filter(|e| e.path().is_dir()) {
                            let sub_name = sub.file_name();
                            if ignored_save_directory_name(&sub_name)
                                || is_non_game_vendor_or_app(&sub_name)
                            {
                                continue;
                            }
                            if let Some(s) = sub_name.to_str() {
                                if dir_name_matches_game(s, &keys)
                                    && looks_like_game_save_dir(&sub.path())
                                {
                                    push_dir(sub.path());
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    found.into_values().collect()
}

fn sanitize_backup_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            _ => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "Game".to_string()
    } else {
        trimmed.chars().take(64).collect()
    }
}

fn format_utc_stamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86400) as i64;
    let sod = secs % 86400;
    let h = sod / 3600;
    let m = (sod % 3600) / 60;
    let s = sod % 60;
    // Перевод дней от эпохи Unix в календарную дату UTC
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let yr = if mo <= 2 { y + 1 } else { y };
    format!("{yr:04}-{mo:02}-{d:02}_{h:02}-{m:02}-{s:02}")
}

/// Папка резервных копий конкретной игры в документах пользователя.
fn game_backup_dir(game_name: &str) -> PathBuf {
    env_path("USERPROFILE")
        .map(|u| u.join("Documents"))
        .unwrap_or_else(std::env::temp_dir)
        .join("Eclipse Studio Backups")
        .join(sanitize_backup_name(game_name))
}

/// Быстро архивирует сохранения указанной игры в Documents\Eclipse Studio Backups\<Игра> (до 5 копий)
pub(crate) fn backup_game_saves(
    game_name: &str,
    appid: Option<u64>,
    game_dir: Option<&Path>,
) -> Result<GameSaveBackupSummary, String> {
    let save_dirs = find_game_save_dirs(game_name, appid, game_dir);
    if save_dirs.is_empty() {
        return Err(format!(
            "Папки сохранений для «{game_name}» не найдены. Вы можете найти их вручную во вкладке «Сохранения»."
        ));
    }

    let raw_paths: Vec<String> = save_dirs
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    save_safety::validate_sources(&raw_paths)?;

    let safe_name = sanitize_backup_name(game_name);
    let backup_dir = game_backup_dir(game_name);
    fs::create_dir_all(&backup_dir)
        .map_err(|e| format!("Не удалось создать папку бэкапов: {e}"))?;

    let archive_name = format!("{safe_name}_{}.zip", format_utc_stamp());
    let archive_path = backup_dir.join(&archive_name);

    let stage = tempfile::tempdir().map_err(|e| e.to_string())?;
    let mut manifest = SaveManifest {
        schema_version: 1,
        created_unix: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
        items: vec![],
    };

    let mut total_files = 0u64;
    for (index, source) in save_dirs.iter().enumerate() {
        crate::safe_path::root(source)?;
        let folder = safe_folder_name(
            source.file_name().unwrap_or_else(|| OsStr::new("Saves")),
            index,
        );
        let target = stage.path().join(&folder);
        fs::create_dir_all(&target).map_err(|e| e.to_string())?;
        for entry in WalkDir::new(source)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| !ignored_save_entry(e))
        {
            let entry = entry.map_err(|e| format!("Ошибка чтения сохранений: {e}"))?;
            if entry.path() == source {
                continue;
            }
            let rel = entry
                .path()
                .strip_prefix(source)
                .map_err(|e| e.to_string())?;
            crate::safe_path::child(source, entry.path())?;
            let dest = crate::safe_path::join(&target, &rel.to_string_lossy())?;
            let metadata = fs::symlink_metadata(entry.path()).map_err(|e| e.to_string())?;
            if crate::safe_path::is_link(&metadata) {
                continue;
            }
            if metadata.is_dir() {
                fs::create_dir_all(dest).map_err(|e| e.to_string())?;
            } else if metadata.is_file() {
                crate::durable::copy(entry.path(), &dest)?;
                total_files = total_files.saturating_add(1);
            }
        }
        manifest.items.push(SaveManifestItem {
            folder,
            target: portable_path(source),
        });
    }

    if total_files == 0 {
        return Err(format!("В папках сохранений для «{game_name}» нет файлов."));
    }

    fs::write(
        stage.path().join(SAVE_MANIFEST_NAME),
        serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;

    let tmp_output = tempfile::Builder::new()
        .prefix(".eclipse-quick-save-")
        .suffix(".zip")
        .tempfile_in(&backup_dir)
        .map_err(|e| e.to_string())?;
    let tmp_path = tmp_output.path().to_path_buf();
    let _cleanup = tmp_output.into_temp_path();

    create_zip(stage.path(), &tmp_path)?;
    File::open(&tmp_path)
        .and_then(|f| f.sync_all())
        .map_err(|e| e.to_string())?;
    crate::durable::replace(&tmp_path, &archive_path)?;

    prune_old_backups(&backup_dir, MAX_GAME_BACKUPS);

    let archive_bytes = fs::metadata(&archive_path).map(|m| m.len()).unwrap_or(0);
    Ok(GameSaveBackupSummary {
        game_name: game_name.to_string(),
        folder_count: save_dirs.len(),
        file_count: total_files,
        archive_bytes,
        archive_path: archive_path.to_string_lossy().to_string(),
        backup_dir: backup_dir.to_string_lossy().to_string(),
    })
}
