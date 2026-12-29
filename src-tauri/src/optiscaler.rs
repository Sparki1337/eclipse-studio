//! Модуль OptiScaler: загрузка стабильных и nightly-релизов с GitHub, локальные архивы,
//! установка proxy DLL, настройка OptiScaler.ini и откат изменений по манифесту.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    cell::Cell,
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Mutex, OnceLock,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use walkdir::WalkDir;

#[path = "opti_profiles.rs"]
mod profiles;
use profiles::Profile;
#[path = "opti_cache.rs"]
mod cache;
#[path = "opti_scene.rs"]
mod scene;
#[path = "opti_unity.rs"]
mod unity;

/// Инициализирует каталог кэша OptiScaler (распаковка и результаты анализа).
pub(crate) fn init_cache(base: PathBuf) {
    register_archive_decoders();
    cache::set_base(base);
}

static CANCEL_GENERATION: AtomicU64 = AtomicU64::new(0);
thread_local! {
    static ACTIVE_GENERATION: Cell<Option<u64>> = const { Cell::new(None) };
}

/// Токен операции установки: отмена действует только на уже запущенные операции.
struct InstallToken {
    previous: Option<u64>,
    changed: bool,
}

impl InstallToken {
    fn begin() -> Self {
        let previous = ACTIVE_GENERATION.with(Cell::get);
        if previous.is_some() {
            return Self {
                previous,
                changed: false,
            };
        }
        let generation = CANCEL_GENERATION.load(Ordering::SeqCst);
        ACTIVE_GENERATION.with(|cell| cell.set(Some(generation)));
        Self {
            previous,
            changed: true,
        }
    }

    fn enter(generation: Option<u64>) -> Self {
        let previous = ACTIVE_GENERATION.with(Cell::get);
        if let Some(generation) = generation {
            ACTIVE_GENERATION.with(|cell| cell.set(Some(generation)));
        }
        Self {
            previous,
            changed: generation.is_some(),
        }
    }
}

impl Drop for InstallToken {
    fn drop(&mut self) {
        if self.changed {
            ACTIVE_GENERATION.with(|cell| cell.set(self.previous));
        }
    }
}

fn begin_install() -> InstallToken {
    InstallToken::begin()
}

fn current_generation() -> Option<u64> {
    ACTIVE_GENERATION.with(Cell::get)
}

const STREAMLINE_ARCHIVE_URL: &str =
    "https://github.com/LeoBanned/crocodile-gena-studio-releases/releases/download/optiscaler-assets/streamline.zip";
const LIBXESS_FG_ARCHIVE_URL: &str =
    "https://github.com/LeoBanned/crocodile-gena-studio-releases/releases/download/optiscaler-assets/libxess_fg.zip";
const EMBEDDED_OPTIPATCHER_ASI: &[u8] = include_bytes!("../resources/optiscaler/OptiPatcher.asi");
const OPTIPATCHER_ASI_NAME: &str = "OptiPatcher.asi";
const XEFG_DLL_NAME: &str = "dlssg_to_xefg_intel_is_better.dll";
const PARALLEL_WORKERS: usize = 8;
const PARALLEL_CHUNK_BYTES: u64 = 2 * 1024 * 1024;
const PARALLEL_MIN_BYTES: u64 = 4 * 1024 * 1024;

const MANIFEST_FILE: &str = ".cgs-optiscaler.json";
const BACKUP_DIR: &str = ".cgs-optiscaler-backup";
const INI_FILE: &str = "OptiScaler.ini";
const MAX_RELEASE_JSON_BYTES: usize = 2 * 1024 * 1024;
const MAX_ARCHIVE_BYTES: u64 = 160 * 1024 * 1024;

pub(crate) const SUPPORTED_PROXIES: &[&str] = &["dxgi.dll", "winmm.dll"];
const EXTRA_PROXY_CANDIDATES: &[&str] = &[
    "version.dll",
    "dbghelp.dll",
    "d3d12.dll",
    "winhttp.dll",
    "nvngx.dll",
];
const XEFG_VERSION_FILE: &str = ".dlssg-to-xefg-version";
const XEFG_SOURCE_FAKEMICHAU: &str = "fakemichau";
const XEFG_SOURCE_VALARCK: &str = "valarck";
const XEFG_REPO_FAKEMICHAU: &str = "FakeMichau/dlssg-to-xefg";
const XEFG_REPO_VALARCK: &str = "Valarck82/xefg-FakeMichau-tuned-by-Valarck";
const XEFG_VALARCK_DIR: &str = "optiscaler/custom/dlssg-to-xefg-vlck";
const XEFG_VALARCK_DLL_DIR: &str = "optiscaler/custom/dlssg-to-xefg-vlck/dlssg";
const XEFG_FAKEMICHAU_DIR: &str = "optiscaler/custom/FakeMichau/dlssg";

fn normalize_xefg_source(source: Option<&str>) -> &'static str {
    match source
        .map(str::trim)
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "valarck" | "vlck" => XEFG_SOURCE_VALARCK,
        _ => XEFG_SOURCE_FAKEMICHAU,
    }
}

fn xefg_repo(source: &str) -> &'static str {
    if normalize_xefg_source(Some(source)) == XEFG_SOURCE_VALARCK {
        XEFG_REPO_VALARCK
    } else {
        XEFG_REPO_FAKEMICHAU
    }
}

fn xefg_cache_dir(base_dir: &Path, source: &str) -> PathBuf {
    base_dir.join("optiscaler").join(
        if normalize_xefg_source(Some(source)) == XEFG_SOURCE_VALARCK {
            "xefg-vlck"
        } else {
            "xefg"
        },
    )
}

fn xefg_releases_cache_path(base_dir: &Path, source: &str) -> PathBuf {
    base_dir.join("optiscaler").join(
        if normalize_xefg_source(Some(source)) == XEFG_SOURCE_VALARCK {
            "releases-dlssg-to-xefg-vlck.json"
        } else {
            "releases-dlssg-to-xefg.json"
        },
    )
}

fn pick_xefg_asset<'a>(assets: &'a [GitHubAsset], source: &str) -> Option<&'a GitHubAsset> {
    let valarck = normalize_xefg_source(Some(source)) == XEFG_SOURCE_VALARCK;
    let mut candidates: Vec<&GitHubAsset> = assets
        .iter()
        .filter(|a| {
            let lower = a.name.to_ascii_lowercase();
            (lower.ends_with(".zip") || lower.ends_with(".7z"))
                && !lower.contains("source")
                && !lower.contains("sha256")
                && is_allowed_download_url(&a.browser_download_url)
        })
        .collect();
    if valarck {
        let vlck: Vec<&GitHubAsset> = candidates
            .iter()
            .copied()
            .filter(|a| a.name.to_ascii_lowercase().contains("vlck"))
            .collect();
        if !vlck.is_empty() {
            candidates = vlck;
        }
    }
    candidates.into_iter().next()
}

const SKIP_DIRS: &[&str] = &[
    "_redist",
    "__redist",
    "__installer",
    "__overlay",
    "_support",
    "redistributables",
    "prerequisites",
    ".backup_orig",
    ".cgs-optiscaler-backup",
    "_commonredist",
    "redist",
    "directx",
    "installers",
    "crashreport",
    "crashhandler",
    "easyanticheat",
    "battleye",
    "__pycache__",
    "engine",
];

const SKIP_EXE_PREFIXES: &[&str] = &[
    "unins",
    "crash",
    "redist",
    "vc_redist",
    "dxsetup",
    "ueprereqsetup",
    "easyanticheat",
    "beservice",
    "beclient",
    "unitycrashhandler",
    "zfgamebrowser",
    "epicwebhelper",
    "unrealcefsubprocess",
    "cefprocess",
    "steamerrorreporter",
    "bugsplat",
    "crs-handler",
    "crs-uploader",
];

const DEFAULT_OPTISCALER_INI: &str = r#"[Upscalers]
Dx12Upscaler=auto
Dx11Upscaler=auto
VulkanUpscaler=auto

[Spoofing]
Dxgi=auto

[Menu]
OverlayMenu=true
ShortcutKey=0x2D
ShowFps=false
"#;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OptiRelease {
    pub tag: String,
    pub name: String,
    pub channel: String,
    pub published_at: String,
    pub prerelease: bool,
    pub asset_name: String,
    pub download_url: String,
    pub size: u64,
    pub cached: bool,
    #[serde(default)]
    pub digest: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OptiReleasesResponse {
    pub channel: String,
    pub releases: Vec<OptiRelease>,
    pub source: &'static str,
    pub stale: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OptiConfig {
    #[serde(default = "default_auto")]
    pub gpu_preset: String,
    #[serde(default = "default_auto")]
    pub upscaler: String,
    #[serde(default = "default_spoofing")]
    pub spoofing: String,
    #[serde(default = "default_shortcut")]
    pub shortcut_key: String,
    #[serde(default = "default_true")]
    pub overlay_menu: bool,
    #[serde(default)]
    pub show_fps: bool,
    #[serde(default = "default_auto")]
    pub fg_enabled: String,
    #[serde(default = "default_auto")]
    pub fg_input: String,
    #[serde(default = "default_auto")]
    pub fg_output: String,
    #[serde(default = "default_auto")]
    pub fg_nvgx: String,
    #[serde(default)]
    pub load_asi_plugins: bool,
    #[serde(default)]
    pub log_to_file: bool,
}

fn default_auto() -> String {
    "auto".to_string()
}
fn default_spoofing() -> String {
    "auto".to_string()
}
fn default_shortcut() -> String {
    "0x2D".to_string()
}
fn default_true() -> bool {
    true
}

impl Default for OptiConfig {
    fn default() -> Self {
        Self {
            gpu_preset: "auto".to_string(),
            upscaler: "auto".to_string(),
            spoofing: "auto".to_string(),
            shortcut_key: "0x2D".to_string(),
            overlay_menu: true,
            show_fps: false,
            fg_enabled: "auto".to_string(),
            fg_input: "auto".to_string(),
            fg_output: "auto".to_string(),
            fg_nvgx: "auto".to_string(),
            load_asi_plugins: false,
            log_to_file: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OptiQuickRow {
    pub label: String,
    pub value: String,
    pub updated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OptiQuickResult {
    pub success: bool,
    pub badge: String,
    pub title: String,
    pub subtitle: String,
    pub rows: Vec<OptiQuickRow>,
    pub install_dir: Option<String>,
    pub reveal_path: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OptiManifest {
    pub version: String,
    pub channel: String,
    pub proxy_dll: String,
    pub installed_files: Vec<String>,
    pub backed_up_files: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bridge_version: Option<String>,
    pub installed_at: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OptiExeCandidate {
    pub path: String,
    pub relative_path: String,
    pub install_dir: String,
    pub has_optiscaler: bool,
    pub installed_version: Option<String>,
    pub installed_proxy: Option<String>,
    pub existing_proxies: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OptiInspectResult {
    pub profile: Option<Profile>,
    pub game_dir: String,
    pub game_name: String,
    pub engine: String,
    pub exes: Vec<OptiExeCandidate>,
    pub selected_exe: Option<String>,
    pub detected_upscalers: Vec<String>,
    pub scene_feed_available: bool,
    pub is_vulkan: bool,
    pub installed: bool,
    pub managed: bool,
    pub installed_version: Option<String>,
    pub installed_channel: Option<String>,
    pub installed_proxy: Option<String>,
    pub fg_plugins_installed: bool,
    pub bridge_version: Option<String>,
    pub unity_bridge_installed: bool,
    pub mfg_unlocker_installed: bool,
    pub mfg_unlocker_version: Option<String>,
    pub xefg_installed: bool,
    pub xefg_version: Option<String>,
    pub xefg_variant: Option<String>,
    pub config: OptiConfig,
    pub raw_ini: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OptiCacheInfo {
    pub size_bytes: u64,
    pub file_count: usize,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OptiInstallRequest {
    pub exe_path: String,
    pub channel: String,
    pub version: String,
    pub asset_name: Option<String>,
    pub download_url: Option<String>,
    pub local_archive_path: Option<String>,
    pub proxy_dll: String,
    #[serde(default)]
    pub digest: Option<String>,
    #[serde(default)]
    pub unity_bridge_version: Option<String>,
    #[serde(default)]
    pub unity_mfg_version: Option<String>,
    #[serde(default)]
    pub unity_xefg_version: Option<String>,
    #[serde(default)]
    pub config: OptiConfig,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OptiSaveConfigRequest {
    pub exe_path: String,
    pub config: Option<OptiConfig>,
    pub raw_ini: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OptiActionResult {
    pub success: bool,
    pub message: String,
    pub logs: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct OptiProgressEvent {
    phase: String,
    message: String,
    downloaded: u64,
    total: u64,
    percent: f64,
    speed_bps: f64,
}

fn emit_progress(
    app: Option<&AppHandle>,
    phase: &str,
    message: impl Into<String>,
    downloaded: u64,
    total: u64,
    speed_bps: f64,
) {
    let Some(app) = app else {
        return;
    };
    let percent = if total > 0 {
        ((downloaded as f64 / total as f64) * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };
    let _ = app.emit(
        "optiscaler:progress",
        OptiProgressEvent {
            phase: phase.to_string(),
            message: message.into(),
            downloaded,
            total,
            percent,
            speed_bps,
        },
    );
}

fn check_cancelled() -> Result<(), String> {
    if let Some(generation) = current_generation() {
        if CANCEL_GENERATION.load(Ordering::SeqCst) != generation {
            return Err("Установка отменена пользователем".into());
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OptiLauncherGame {
    pub launcher: String,
    pub launcher_name: String,
    pub name: String,
    pub game_dir: String,
    pub app_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OptiGameBadge {
    pub bridge_version: Option<String>,
    pub scene_feed_disabled: bool,
    pub scene_feed_available: bool,
    pub game_dir: String,
    pub installed: bool,
    pub version: Option<String>,
    pub channel: Option<String>,
    pub proxy_dll: Option<String>,
    pub mfg_version: Option<String>,
    pub xefg_version: Option<String>,
    pub xefg_variant: Option<String>,
    pub upscalers: Vec<String>,
    pub is_vulkan: bool,
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}

fn display_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    if let Some(unc) = text.strip_prefix("\\\\?\\UNC\\") {
        format!("\\\\{unc}")
    } else {
        text.strip_prefix("\\\\?\\").unwrap_or(&text).to_string()
    }
}

fn normalize_channel(channel: &str) -> &'static str {
    if channel.eq_ignore_ascii_case("nightly") {
        "nightly"
    } else {
        "stable"
    }
}

pub(crate) fn validate_proxy_name(proxy: &str) -> Result<&'static str, String> {
    let trimmed = proxy.trim();
    SUPPORTED_PROXIES
        .iter()
        .chain(EXTRA_PROXY_CANDIDATES.iter())
        .copied()
        .find(|allowed| allowed.eq_ignore_ascii_case(trimmed))
        .ok_or_else(|| format!("Неподдерживаемое имя proxy DLL: {trimmed}"))
}

fn is_allowed_download_url(value: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(value) else {
        return false;
    };
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    matches!(
        host.as_str(),
        "github.com"
            | "api.github.com"
            | "objects.githubusercontent.com"
            | "release-assets.githubusercontent.com"
            | "github-releases.githubusercontent.com"
    )
}

fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "optiscaler.7z".to_string()
    } else {
        cleaned
    }
}

fn archive_cache_path(base_dir: &Path, channel: &str, asset_name: &str) -> PathBuf {
    base_dir
        .join("optiscaler")
        .join("archives")
        .join(normalize_channel(channel))
        .join(sanitize_filename(asset_name))
}

fn releases_cache_path(base_dir: &Path, channel: &str) -> PathBuf {
    base_dir
        .join("optiscaler")
        .join(format!("releases-{}.json", normalize_channel(channel)))
}

fn pick_best_asset(assets: &[GitHubAsset]) -> Option<&GitHubAsset> {
    let candidates: Vec<&GitHubAsset> = assets
        .iter()
        .filter(|asset| {
            let lower = asset.name.to_ascii_lowercase();
            (lower.ends_with(".7z") || lower.ends_with(".zip"))
                && !lower.contains("source")
                && !lower.contains("pdb")
                && asset.size > 10_000
                && asset.size <= MAX_ARCHIVE_BYTES
                && is_allowed_download_url(&asset.browser_download_url)
        })
        .collect();
    if candidates.is_empty() {
        return None;
    }
    candidates.iter().copied().max_by_key(|asset| {
        let lower = asset.name.to_ascii_lowercase();
        let mut score = 0i32;
        if lower.contains("optiscaler") {
            score += 40;
        }
        if lower.ends_with(".7z") {
            score += 10;
        }
        if lower.ends_with(".zip") {
            score += 5;
        }
        if lower.contains("debug") {
            score -= 20;
        }
        score
    })
}

#[derive(Clone)]
struct AssetMeta {
    digest: String,
    size: u64,
}

static ASSET_META: OnceLock<Mutex<HashMap<String, AssetMeta>>> = OnceLock::new();

fn asset_meta_cache() -> &'static Mutex<HashMap<String, AssetMeta>> {
    ASSET_META.get_or_init(|| Mutex::new(HashMap::new()))
}

fn remember_asset_meta(url: &str, digest: &str, size: u64) -> Result<AssetMeta, String> {
    let digest =
        crate::download::normalize_sha256(digest).ok_or("Некорректная SHA-256 файла релиза")?;
    let meta = AssetMeta { digest, size };
    if let Ok(mut cache) = asset_meta_cache().lock() {
        cache.insert(url.to_string(), meta.clone());
    }
    Ok(meta)
}

fn cached_asset_meta(url: &str) -> Option<AssetMeta> {
    asset_meta_cache().lock().ok()?.get(url).cloned()
}

/// Ищет сохранённые метаданные ассета в кэшах релизов, чтобы не зависеть от лимита GitHub API.
fn cached_release_meta(base_dir: &Path, url: &str) -> Option<AssetMeta> {
    let opti = base_dir.join("optiscaler");
    let entries = fs::read_dir(&opti).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.starts_with("releases-") || !name.ends_with(".json") {
            continue;
        }
        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(releases) = serde_json::from_str::<Vec<OptiRelease>>(&content) else {
            continue;
        };
        for release in releases {
            if release.download_url != url {
                continue;
            }
            let Some(digest) = release
                .digest
                .as_deref()
                .and_then(crate::download::normalize_sha256)
            else {
                continue;
            };
            if release.size > 0 && release.size <= MAX_ARCHIVE_BYTES {
                return Some(AssetMeta {
                    digest,
                    size: release.size,
                });
            }
        }
    }
    None
}

fn asset_digest(asset: &GitHubAsset) -> Result<String, String> {
    asset
        .digest
        .as_deref()
        .and_then(crate::download::normalize_sha256)
        .ok_or_else(|| format!("GitHub не предоставил SHA-256 для {}", asset.name))
}

fn asset_meta(asset: &GitHubAsset) -> Result<AssetMeta, String> {
    let digest = asset_digest(asset)?;
    if asset.size == 0 || asset.size > MAX_ARCHIVE_BYTES {
        return Err(format!("Недопустимый размер файла {}", asset.name));
    }
    remember_asset_meta(&asset.browser_download_url, &digest, asset.size)
}

fn parse_release_url(url: &str) -> Option<(String, String, String)> {
    let parsed = reqwest::Url::parse(url).ok()?;
    if parsed.scheme() != "https"
        || !parsed
            .host_str()?
            .trim_end_matches('.')
            .eq_ignore_ascii_case("github.com")
    {
        return None;
    }
    let segments: Vec<&str> = parsed.path_segments()?.collect();
    if segments.len() < 6 || segments[2] != "releases" || segments[3] != "download" {
        return None;
    }
    let repo = format!("{}/{}", segments[0], segments[1]);
    let name = segments[segments.len() - 1].to_string();
    let tag = segments[4..segments.len() - 1].join("/");
    (!tag.is_empty() && !name.is_empty()).then_some((repo, tag, name))
}

fn allowed_release_repo(repo: &str) -> bool {
    matches!(
        repo,
        "optiscaler/OptiScaler"
            | "optiscaler/OptiScaler-nightly"
            | "cdozdil/UnityUpscalerBridge"
            | "dashdogy/MFG-Unlocker"
            | "FakeMichau/dlssg-to-xefg"
            | "Valarck82/xefg-FakeMichau-tuned-by-Valarck"
            | "LeoBanned/crocodile-gena-studio-releases"
    )
}

fn encode_path_segment(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn resolve_asset_meta(url: &str, asset_name: &str) -> Result<AssetMeta, String> {
    if let Some(meta) = cached_asset_meta(url) {
        return Ok(meta);
    }
    if !is_allowed_download_url(url) {
        return Err("Недопустимый URL загрузки OptiScaler".into());
    }
    let (repo, tag, name) = parse_release_url(url).ok_or("Некорректная ссылка на релиз GitHub")?;
    if !allowed_release_repo(&repo) {
        return Err(format!("Недопустимый репозиторий релиза: {repo}"));
    }
    if !name.eq_ignore_ascii_case(asset_name.trim()) {
        return Err("Имя файла не совпадает со ссылкой релиза".into());
    }
    let api_url = format!(
        "https://api.github.com/repos/{repo}/releases/tags/{}",
        encode_path_segment(&tag)
    );
    let client = http_client(20)?;
    let response = client
        .get(&api_url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Не удалось получить данные релиза {repo}: {e}"))?;
    let mut bytes = Vec::new();
    response
        .take(MAX_RELEASE_JSON_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Ошибка чтения ответа GitHub: {e}"))?;
    if bytes.len() > MAX_RELEASE_JSON_BYTES {
        return Err("Ответ GitHub превышает допустимый размер".into());
    }
    let release: GitHubRelease =
        serde_json::from_slice(&bytes).map_err(|e| format!("Некорректный JSON релиза: {e}"))?;
    let asset = release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(&name) && a.browser_download_url == url)
        .ok_or_else(|| format!("Файл {name} не найден в релизе {tag}"))?;
    asset_meta(asset)
}

fn cached_archive_matches(path: &Path, expected: &str) -> Result<bool, String> {
    if !path.is_file() {
        return Ok(false);
    }
    let actual = crate::durable::hash_file(path)?;
    Ok(actual.eq_ignore_ascii_case(expected))
}

fn cached_meta_from_sidecar(cached: &Path) -> Result<Option<AssetMeta>, String> {
    if !cached.is_file() {
        return Ok(None);
    }
    let Some(digest) = crate::download::read_sha256_sidecar(cached) else {
        return Ok(None);
    };
    if !cached_archive_matches(cached, &digest)? {
        return Ok(None);
    }
    let size = fs::metadata(cached).map(|m| m.len()).unwrap_or(0);
    Ok(Some(AssetMeta { digest, size }))
}

fn resolve_asset_meta_cached(
    url: &str,
    asset_name: &str,
    provided_digest: Option<&str>,
    cached: &Path,
    base_dir: &Path,
) -> Result<AssetMeta, String> {
    if let Some(provided) = provided_digest.and_then(crate::download::normalize_sha256) {
        let size = if cached.is_file() && cached_archive_matches(cached, &provided)? {
            fs::metadata(cached).map(|m| m.len()).unwrap_or(0)
        } else {
            0
        };
        let meta = AssetMeta {
            digest: provided,
            size,
        };
        let _ = remember_asset_meta(url, &meta.digest, meta.size);
        return Ok(meta);
    }
    if let Some(meta) = cached_meta_from_sidecar(cached)? {
        let _ = remember_asset_meta(url, &meta.digest, meta.size);
        return Ok(meta);
    }
    if let Some(meta) = cached_asset_meta(url) {
        return Ok(meta);
    }
    if let Some(meta) = cached_release_meta(base_dir, url) {
        let _ = remember_asset_meta(url, &meta.digest, meta.size);
        return Ok(meta);
    }
    resolve_asset_meta(url, asset_name)
}

fn resolve_fixed_asset_meta(
    url: &str,
    asset_name: &str,
    cached_path: &Path,
    base_dir: &Path,
) -> Result<AssetMeta, String> {
    if let Some(meta) = cached_meta_from_sidecar(cached_path)? {
        return Ok(meta);
    }
    if let Some(meta) = cached_asset_meta(url) {
        return Ok(meta);
    }
    if let Some(meta) = cached_release_meta(base_dir, url) {
        let _ = remember_asset_meta(url, &meta.digest, meta.size);
        return Ok(meta);
    }
    resolve_asset_meta(url, asset_name)
}

fn ensure_archive_cached(
    url: &str,
    dest: &Path,
    app: Option<&AppHandle>,
    label: &str,
    meta: &AssetMeta,
) -> Result<(), String> {
    if dest.is_file() {
        if cached_archive_matches(dest, &meta.digest)? {
            let _ = crate::download::write_sha256_sidecar(dest, &meta.digest);
            return Ok(());
        }
        let _ = fs::remove_file(dest);
        let _ = fs::remove_file(crate::download::sha256_sidecar_path(dest));
    }
    let expected_size = (meta.size > 0).then_some(meta.size);
    download_archive(url, dest, app, label, &meta.digest, expected_size)
}

fn http_client(timeout_secs: u64) -> Result<reqwest::blocking::Client, String> {
    crate::http_pool::client_with_timeout(timeout_secs).cloned()
}

fn fetch_github_releases(channel: &str, base_dir: &Path) -> Result<Vec<OptiRelease>, String> {
    let channel = normalize_channel(channel);
    let repo = if channel == "nightly" {
        "optiscaler/OptiScaler-nightly"
    } else {
        "optiscaler/OptiScaler"
    };
    let url = format!("https://api.github.com/repos/{repo}/releases?per_page=20");
    let client = http_client(15)?;
    let response = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Не удалось получить релизы GitHub ({repo}): {e}"))?;

    let mut bytes = Vec::new();
    response
        .take(MAX_RELEASE_JSON_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Ошибка чтения ответа GitHub: {e}"))?;
    if bytes.len() > MAX_RELEASE_JSON_BYTES {
        return Err("Ответ GitHub превышает допустимый размер".into());
    }

    let raw: Vec<GitHubRelease> =
        serde_json::from_slice(&bytes).map_err(|e| format!("Некорректный JSON релизов: {e}"))?;

    let mut releases = Vec::new();
    for item in raw {
        if item.draft {
            continue;
        }
        let Some(asset) = pick_best_asset(&item.assets) else {
            continue;
        };
        let Ok(meta) = asset_meta(asset) else {
            // Старые релизы без SHA-256 пропускаем, не ломая весь список
            continue;
        };
        let cache_file = archive_cache_path(base_dir, channel, &asset.name);
        releases.push(OptiRelease {
            tag: item.tag_name.clone(),
            name: item
                .name
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| item.tag_name.clone()),
            channel: channel.to_string(),
            published_at: item.published_at.unwrap_or_default(),
            prerelease: item.prerelease || channel == "nightly",
            asset_name: asset.name.clone(),
            download_url: asset.browser_download_url.clone(),
            size: asset.size,
            cached: cache_file.is_file(),
            digest: Some(format!("sha256:{}", meta.digest)),
        });
    }
    Ok(releases)
}

pub(crate) fn load_cached_releases(
    base_dir: &Path,
    channel: &str,
) -> Option<(Vec<OptiRelease>, bool)> {
    let path = releases_cache_path(base_dir, channel);
    let meta = fs::metadata(&path).ok()?;
    let fresh = meta
        .modified()
        .ok()
        .and_then(|m| m.elapsed().ok())
        .is_some_and(|age| age < Duration::from_secs(15 * 60));
    let content = fs::read_to_string(&path).ok()?;
    let mut releases: Vec<OptiRelease> = serde_json::from_str(&content).ok()?;
    for item in &mut releases {
        item.cached = archive_cache_path(base_dir, channel, &item.asset_name).is_file();
        if let Some(digest) = item.digest.as_deref() {
            let _ = remember_asset_meta(&item.download_url, digest, item.size);
        }
    }
    Some((releases, fresh))
}

fn save_cached_releases(base_dir: &Path, channel: &str, releases: &[OptiRelease]) {
    let path = releases_cache_path(base_dir, channel);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
        if let Ok(mut temp) = tempfile::NamedTempFile::new_in(parent) {
            if let Ok(json) = serde_json::to_vec_pretty(releases) {
                if temp.write_all(&json).is_ok() {
                    let _ = temp.persist(&path);
                }
            }
        }
    }
}

pub(crate) fn load_releases_impl(
    base_dir: &Path,
    channel: &str,
    refresh: bool,
) -> OptiReleasesResponse {
    let channel = normalize_channel(channel);
    if !refresh {
        if let Some((cached, fresh)) = load_cached_releases(base_dir, channel) {
            if fresh && !cached.is_empty() {
                return OptiReleasesResponse {
                    channel: channel.to_string(),
                    releases: cached,
                    source: "cache",
                    stale: false,
                    error: None,
                };
            }
        }
    }
    match fetch_github_releases(channel, base_dir) {
        Ok(releases) => {
            save_cached_releases(base_dir, channel, &releases);
            OptiReleasesResponse {
                channel: channel.to_string(),
                releases,
                source: "github",
                stale: false,
                error: None,
            }
        }
        Err(error) => {
            if let Some((cached, _)) = load_cached_releases(base_dir, channel) {
                return OptiReleasesResponse {
                    channel: channel.to_string(),
                    releases: cached,
                    source: "cache",
                    stale: true,
                    error: Some(error),
                };
            }
            OptiReleasesResponse {
                channel: channel.to_string(),
                releases: Vec::new(),
                source: "none",
                stale: true,
                error: Some(error),
            }
        }
    }
}

fn read_manifest(dir: &Path) -> Option<OptiManifest> {
    let content = fs::read_to_string(dir.join(MANIFEST_FILE)).ok()?;
    let mut manifest: OptiManifest = serde_json::from_str(&content).ok()?;
    // Определяем ручное переименование в памяти: сканирование не должно писать в папку игры
    if let Some(name) = renamed_proxy(dir, &manifest) {
        for file in &mut manifest.installed_files {
            if file.eq_ignore_ascii_case(&manifest.proxy_dll) {
                *file = name.into();
            }
        }
        manifest.proxy_dll = name.into();
    }
    Some(manifest)
}

/// Ищет proxy DLL OptiScaler, переименованный пользователем вручную.
fn renamed_proxy(dir: &Path, manifest: &OptiManifest) -> Option<&'static str> {
    let original = validate_proxy_name(&manifest.proxy_dll).ok()?;
    if !manifest
        .installed_files
        .iter()
        .any(|f| f.eq_ignore_ascii_case(original))
        || dir.join(original).try_exists().ok()?
        || dir
            .join(format!("{original}.cgs-disabled"))
            .try_exists()
            .ok()?
    {
        return None;
    }
    let mut found = None;
    for &name in SUPPORTED_PROXIES
        .iter()
        .chain(EXTRA_PROXY_CANDIDATES.iter())
    {
        if name == original {
            continue;
        }
        let active = dir.join(name);
        let disabled = dir.join(format!("{name}.cgs-disabled"));
        let path = match (active.try_exists().ok()?, disabled.try_exists().ok()?) {
            (true, false) => active,
            (false, true) => disabled,
            (true, true) => return None,
            _ => continue,
        };
        let meta = fs::symlink_metadata(&path).ok()?;
        if !meta.is_file() || meta.len() > 128 * 1024 * 1024 {
            continue;
        }
        let bytes = fs::read(path).ok()?;
        if bytes.starts_with(b"MZ")
            && contains_bytes(&bytes, b"O\0p\0t\0i\0S\0c\0a\0l\0e\0r\0.\0d\0l\0l\0")
        {
            if found.is_some() {
                return None;
            }
            found = Some(name);
        }
    }
    found
}

fn write_manifest(dir: &Path, manifest: &OptiManifest) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(manifest)
        .map_err(|e| format!("Ошибка сериализации манифеста: {e}"))?;
    crate::durable::write(&dir.join(MANIFEST_FILE), &json)
}

fn is_skipped_dir(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    SKIP_DIRS.iter().any(|skip| *skip == lower)
}

fn is_skipped_exe(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
    let key = exe_key(stem);
    matches!(
        key.as_str(),
        "crocodilehv"
            | "eclipsehv"
            | "activationui"
            | "overlayinjector"
            | "quicksfv"
            | "languageselector"
            | "languagechanger"
            | "languageswitcher"
            | "langselector"
            | "nvprofilefixer"
            | "crsvideo"
            | "setup"
            | "installer"
            | "install"
            | "dxsetup"
            | "ealink"
            | "ealauncher"
            | "eadesktop"
            | "easteamproxy"
            | "eaclauncher"
            | "startprotectedgame"
            | "ue4prereqsetupx64"
            | "dotnetfx"
            | "oalinst"
            | "steamservice"
            | "unitycrashhandler64"
            | "vcdeploy"
            | "bugreporter"
            | "dxwebsetup"
            | "dotnet"
            | "vcinstall"
            | "vcredistx64"
            | "vcredistx86"
            | "epicwebhelper"
            | "aceservice64"
            | "acesetup64"
    ) || key.ends_with("crashhandler")
        || key.ends_with("crashuploader")
        || key.ends_with("dedicatedserver")
        || key.starts_with("eosbootstrapper")
        || key.starts_with("eosoverlayrenderer")
        || SKIP_EXE_PREFIXES.iter().any(|p| lower.starts_with(p))
        || lower.contains("uninstall")
        || lower.contains("crashreport")
        || lower.contains("crashpad")
        || lower.contains("webhelper")
        || lower.contains("cefsubprocess")
        || lower.contains("dxwebsetup")
        || lower.contains("vcredist")
        || lower.contains("prereq")
        || lower.contains("bugsplat")
        || lower.contains("reportbug")
        || lower.contains("updater")
        || lower.contains("benchmark")
        || (lower.contains("launcher") && lower.contains("prereq"))
}

fn exe_key(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Проверяет, начинается ли имя EXE с названия папки игры (например, Game-Win64-Shipping).
fn matches_game_title(root: &Path, exe: &Path) -> bool {
    let Some(title) = root.file_name().and_then(|v| v.to_str()) else {
        return false;
    };
    let Some(stem) = exe.file_stem().and_then(|v| v.to_str()) else {
        return false;
    };
    let title = exe_key(title);
    let key = exe_key(stem);
    !title.is_empty()
        && key.strip_prefix(&title).is_some_and(|tail| {
            matches!(
                tail,
                "" | "x64" | "win64" | "dx11" | "dx12" | "win64shipping" | "wingdkshipping"
            )
        })
}

fn score_exe(root: &Path, rel_path: &str, file_size: u64, has_optiscaler: bool) -> i64 {
    let lower = rel_path.to_ascii_lowercase();
    let depth = rel_path.matches(['\\', '/']).count() as i64;
    let mut score: i64 = (file_size / (1024 * 1024)).min(500) as i64;
    if has_optiscaler {
        score += 10_000;
    }
    let path = Path::new(rel_path);
    if matches_game_title(root, path) {
        score += 1_800;
    }
    // У Unity-игр рядом с EXE лежит папка <Имя>_Data — это надёжный признак основного файла
    if let (Some(dir), Some(stem)) = (path.parent(), path.file_stem()) {
        let mut data = stem.to_os_string();
        data.push("_Data");
        if root.join(dir).join(data).is_dir() {
            score += 2_500;
        }
    }
    if lower.ends_with("-win64-shipping.exe") || lower.ends_with("-wingdk-shipping.exe") {
        score += 2_000;
    } else if lower.contains("binaries\\win64\\") || lower.contains("binaries/win64/") {
        score += 1_200;
    }
    if lower.contains("launcher") {
        score -= 400;
    }
    if lower.contains("setup") || lower.contains("config") || lower.contains("tool") {
        score -= 600;
    }
    score - depth * 40
}

fn detect_engine(game_dir: &Path, exes: &[OptiExeCandidate]) -> String {
    if exes.iter().any(|e| {
        let l = e.relative_path.to_ascii_lowercase();
        l.contains("binaries\\win64\\")
            || l.contains("binaries/win64/")
            || l.ends_with("-shipping.exe")
    }) || game_dir.join("Engine").join("Binaries").is_dir()
    {
        return "Unreal Engine".to_string();
    }
    if game_dir.join("UnityPlayer.dll").is_file() {
        return "Unity".to_string();
    }
    "Standard".to_string()
}

fn detect_upscaler_tags(game_dir: &Path) -> Vec<String> {
    scan_upscaler_dlls(game_dir, false).0
}

#[path = "ray_reconstruction.rs"]
pub(crate) mod ray_reconstruction;

#[path = "smart_menu.rs"]
pub(crate) mod smart_menu;

#[path = "fg_evidence.rs"]
mod fg_evidence;
use fg_evidence::FgEvidence;

/// Сканирует DLL игры и при необходимости собирает доказательства встроенной генерации кадров (с кэшем меток времени).
fn scan_upscaler_dlls(game_dir: &Path, _check_fg: bool) -> (Vec<String>, FgEvidence) {
    cache::analysis(cache::base(), game_dir, "dll", |stamps| {
        let result = scan_native_dlls(game_dir, stamps);
        let complete = !result.1.incomplete;
        (result, complete)
    })
}

fn scan_native_dlls(game_dir: &Path, stamps: &mut Vec<cache::Stamp>) -> (Vec<String>, FgEvidence) {
    const MAX_DLL_DEPTH: usize = 12;
    let mut fg = FgEvidence::default();
    let mut has_dlss = false;
    let mut has_fsr = false;
    let mut has_xess = false;

    for entry in WalkDir::new(game_dir)
        .max_depth(MAX_DLL_DEPTH)
        .into_iter()
        .filter_entry(|e| {
            if !e.file_type().is_dir() {
                return true;
            }
            let name = e.file_name().to_string_lossy().to_ascii_lowercase();
            // Пропускаем тяжёлые папки с ресурсами и собственную папку OptiScaler, чтобы искать только родные апскейлеры игры
            if matches!(
                name.as_str(),
                "content"
                    | "paks"
                    | "movies"
                    | "saved"
                    | "localization"
                    | "audio"
                    | "sound"
                    | "textures"
                    | "optiscaler"
                    | ".cgs-optiscaler-backup"
            ) {
                return false;
            }
            // Не пропускаем папку engine при поиске DLL апскейлеров: плагины UE могут лежать в Engine/Plugins
            name == "engine" || !is_skipped_dir(&name)
        })
    {
        let Ok(entry) = entry else {
            fg.incomplete = true;
            continue;
        };
        if entry.file_type().is_symlink() {
            continue;
        }
        if entry.file_type().is_dir() {
            if entry.depth() == MAX_DLL_DEPTH {
                fg.incomplete = true;
            }
            if let Some(stamp) = cache::stamp(entry.path()) {
                stamps.push(stamp);
            } else {
                fg.incomplete = true;
            }
        }
        if !entry.file_type().is_file() {
            continue;
        }
        let lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if !lower.ends_with(".dll") {
            continue;
        }
        if let Some(stamp) = cache::stamp(entry.path()) {
            stamps.push(stamp);
        } else {
            fg.incomplete = true;
        }
        fg.observe_dll(game_dir, entry.path(), &lower);
        if lower.contains("nvngx_dlss")
            || lower.starts_with("sl.dlss")
            || lower == "sl.interposer.dll"
        {
            has_dlss = true;
        }
        if lower.contains("fidelityfx")
            || lower.contains("ffx_fsr")
            || lower.contains("ffx_backend")
            || lower.starts_with("fsr2")
            || lower.starts_with("fsr3")
            || lower.starts_with("fsr4")
        {
            has_fsr = true;
        }
        if lower.contains("libxess") || lower == "xess.dll" || lower.starts_with("xess_") {
            has_xess = true;
        }
        if has_dlss && has_fsr && has_xess && fg.has_dlss_fg() {
            break;
        }
    }

    let mut tags = Vec::new();
    if has_dlss {
        tags.push("DLSS".to_string());
    }
    if has_fsr {
        tags.push("FSR".to_string());
    }
    if has_xess {
        tags.push("XeSS".to_string());
    }
    (tags, fg)
}

fn infer_upscaler_scan_root(exe_path: &Path, initial_dir: &Path) -> PathBuf {
    let mut cur = if initial_dir.is_file() {
        initial_dir.parent().unwrap_or(initial_dir).to_path_buf()
    } else {
        initial_dir.to_path_buf()
    };
    if let Some(exe_parent) = exe_path.parent() {
        if cur == exe_parent || cur.starts_with(exe_parent) {
            cur = exe_parent.to_path_buf();
        }
    }
    game_root_from_directory(cur)
}

/// Поднимается из подпапок бинарников (например, Game/Game/Binaries/Win64) до корня игры,
/// чтобы не пропустить Engine/Plugins/... и <Project>/Plugins/DLSS/...
fn game_root_from_directory(mut cur: PathBuf) -> PathBuf {
    for _ in 0..3 {
        let name = cur
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let is_bin_leaf = matches!(
            name.as_str(),
            "win64" | "win32" | "win64_shipping" | "x64" | "x86" | "binaries" | "bin" | "retail"
        );
        if is_bin_leaf {
            if let Some(parent) = cur.parent() {
                cur = parent.to_path_buf();
                continue;
            }
        }
        if let Some(parent) = cur.parent() {
            if parent.join("Engine").is_dir() && cur.join("Binaries").is_dir() {
                cur = parent.to_path_buf();
            }
        }
        break;
    }
    cur
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || needle.len() > haystack.len() {
        return false;
    }
    memchr::memmem::find(haystack, needle).is_some()
}

pub(super) struct NeedleSet {
    finders: Vec<memchr::memmem::Finder<'static>>,
}

impl NeedleSet {
    pub(super) fn from_ascii(needles: &[&[u8]]) -> Self {
        Self {
            finders: needles
                .iter()
                .map(|needle| memchr::memmem::Finder::new(*needle).into_owned())
                .collect(),
        }
    }

    pub(super) fn from_owned(needles: Vec<Vec<u8>>) -> Self {
        Self {
            finders: needles
                .into_iter()
                .map(|needle| memchr::memmem::Finder::new(&needle).into_owned())
                .collect(),
        }
    }

    pub(super) fn any(&self, haystack: &[u8]) -> bool {
        self.finders
            .iter()
            .any(|finder| finder.find(haystack).is_some())
    }
}

pub(super) fn marker_needle_set(markers: &[&str]) -> NeedleSet {
    let mut needles = Vec::with_capacity(markers.len() * 2);
    for marker in markers {
        needles.push(marker.as_bytes().to_vec());
        let mut utf16 = Vec::with_capacity(marker.len() * 2);
        for byte in marker.bytes() {
            utf16.push(byte);
            utf16.push(0);
        }
        needles.push(utf16);
    }
    NeedleSet::from_owned(needles)
}

struct UpscalerSigSets {
    dlss: NeedleSet,
    fsr: NeedleSet,
    xess: NeedleSet,
}

fn upscaler_sig_sets() -> &'static UpscalerSigSets {
    static SETS: OnceLock<UpscalerSigSets> = OnceLock::new();
    SETS.get_or_init(|| {
        const DLSS_SIGS: &[&[u8]] = &[
            b"NVSDK_NGX_D3D12_Init",
            b"NVSDK_NGX_D3D11_Init",
            b"NVSDK_NGX_VULKAN_Init",
            b"NVSDK_NGX_Parameter_Set",
            b"nvngx_dlss.dll",
            b"sl.dlss.dll",
            b"slGetFeatureFunction",
        ];
        const FSR_SIGS: &[&[u8]] = &[
            b"ffxFsr2ContextCreate",
            b"ffxFsr2ContextDispatch",
            b"ffxFsr3ContextCreate",
            b"ffxFsr3UpscalerContextCreate",
            b"ffxCreateContext",
            b"FfxFsr2",
            b"FfxFsr3",
            b"amd_fidelityfx_dx12",
            b"amd_fidelityfx_vk",
            b"ffx_fsr2",
            b"ffx_fsr3",
            b"FFX_FSR2_",
            b"FFX_FSR3_",
        ];
        const XESS_SIGS: &[&[u8]] = &[
            b"xessD3D12CreateContext",
            b"xessD3D11CreateContext",
            b"xessVKCreateContext",
            b"xessExecute",
            b"libxess.dll",
            b"libxess_dx11.dll",
        ];
        UpscalerSigSets {
            dlss: NeedleSet::from_ascii(DLSS_SIGS),
            fsr: NeedleSet::from_ascii(FSR_SIGS),
            xess: NeedleSet::from_ascii(XESS_SIGS),
        }
    })
}

/// Потоково сканирует исполняемый файл по 4 МиБ до конца на наличие статически слинкованных
/// символов и ссылок SDK DLSS / FSR / XeSS (например, если FSR2/FSR3 вшит прямо в .exe).
fn detect_upscalers_in_exe(
    exe_path: &Path,
    mut fg: Option<&mut FgEvidence>,
) -> ((bool, bool, bool), bool) {
    let Ok(mut file) = fs::File::open(exe_path) else {
        if let Some(fg) = fg {
            fg.incomplete = true;
        }
        return ((false, false, false), false);
    };
    const CHUNK: usize = 4 * 1024 * 1024;
    const OVERLAP: usize = 128;

    let sigs = upscaler_sig_sets();
    let mut buf = vec![0u8; OVERLAP + CHUNK];
    let mut tail_len = 0usize;
    let mut total_read = 0u64;
    let mut read_failed = false;
    let mut early_exit = false;
    let mut has_dlss = false;
    let mut has_fsr = false;
    let mut has_xess = false;

    let expected_len = file.metadata().ok().map(|m| m.len());
    loop {
        let n = match file.read(&mut buf[tail_len..tail_len + CHUNK]) {
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => {
                read_failed = true;
                break;
            }
        };
        if n == 0 {
            break;
        }
        total_read += n as u64;
        let slice_len = tail_len + n;
        let slice = &buf[..slice_len];

        if !has_dlss && sigs.dlss.any(slice) {
            has_dlss = true;
        }
        if !has_fsr && sigs.fsr.any(slice) {
            has_fsr = true;
        }
        if !has_xess && sigs.xess.any(slice) {
            has_xess = true;
        }
        if let Some(evidence) = fg.as_deref_mut() {
            evidence.observe_exe(slice);
        }
        if has_dlss && has_fsr && has_xess && fg.is_none() {
            early_exit = true;
            break;
        }

        let keep = OVERLAP.min(slice_len);
        buf.copy_within(slice_len - keep..slice_len, 0);
        tail_len = keep;
    }

    let complete = early_exit
        || (!read_failed && total_read > 0 && expected_len.is_none_or(|len| total_read >= len));
    if let Some(evidence) = fg {
        evidence.incomplete |= !complete;
    }
    ((has_dlss, has_fsr, has_xess), complete)
}

/// Глубоко проверяет наличие встроенных апскейлеров (DLL в дереве игры + статические сигнатуры в .exe).
pub(crate) fn detect_upscalers_deep(initial_dir: &Path, exe_path: &Path) -> Vec<String> {
    scan_game_graphics(initial_dir, exe_path, false).0
}

/// Полное сканирование графических возможностей игры: теги апскейлеров и доказательства FG.
fn scan_game_graphics(
    initial_dir: &Path,
    exe_path: &Path,
    check_fg: bool,
) -> (Vec<String>, FgEvidence) {
    let scan_root = infer_upscaler_scan_root(exe_path, initial_dir);
    let (mut tags, mut fg) = scan_upscaler_dlls(&scan_root, check_fg);
    let mut has_dlss = tags.iter().any(|t| t == "DLSS");
    let mut has_fsr = tags.iter().any(|t| t == "FSR");
    let mut has_xess = tags.iter().any(|t| t == "XeSS");

    let needs_fg = check_fg && !fg.has_dlss_fg();
    if check_fg {
        if needs_fg || !(has_dlss && has_fsr && has_xess) {
            // Полный разбор EXE с доказательствами FG для Scene Feed
            let ((exe_dlss, exe_fsr, exe_xess), evidence) =
                cache::analysis(cache::base(), exe_path, "exe", |stamps| {
                    if let Some(stamp) = cache::stamp(exe_path) {
                        stamps.push(stamp);
                    }
                    let mut evidence = FgEvidence::default();
                    let (tags, complete) = detect_upscalers_in_exe(exe_path, Some(&mut evidence));
                    ((tags, evidence), complete)
                });
            if needs_fg {
                fg.merge_exe(evidence);
            }
            has_dlss |= exe_dlss;
            has_fsr |= exe_fsr;
            has_xess |= exe_xess;
        }
    } else if !(has_dlss && has_fsr && has_xess) {
        // Быстрый разбор только тегов апскейлеров без observe_exe
        let (exe_dlss, exe_fsr, exe_xess) =
            cache::analysis(cache::base(), exe_path, "exe-tags", |stamps| {
                if let Some(stamp) = cache::stamp(exe_path) {
                    stamps.push(stamp);
                }
                let (tags, complete) = detect_upscalers_in_exe(exe_path, None);
                (tags, complete)
            });
        has_dlss |= exe_dlss;
        has_fsr |= exe_fsr;
        has_xess |= exe_xess;
    }

    tags.clear();
    if has_dlss {
        tags.push("DLSS".to_string());
    }
    if has_fsr {
        tags.push("FSR".to_string());
    }
    if has_xess {
        tags.push("XeSS".to_string());
    }
    (tags, fg)
}

fn detect_upscalers(game_dir: &Path) -> Vec<String> {
    detect_upscaler_tags(game_dir)
}

fn read_u16_le(buf: &[u8], off: usize) -> Option<u16> {
    let b = buf.get(off..off + 2)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let b = buf.get(off..off + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// Читает таблицу импорта PE исполняемого файла и возвращает true, если игра
/// импортирует `vulkan-1.dll`, но не импортирует `d3d12.dll` / `d3d11.dll` / `d3d9.dll`.
fn pe_imports_vulkan_only(exe_path: &Path) -> bool {
    use std::io::{Seek, SeekFrom};
    let Ok(mut file) = fs::File::open(exe_path) else {
        return false;
    };
    let mut header = vec![0u8; 4096];
    let Ok(n) = file.read(&mut header) else {
        return false;
    };
    header.truncate(n);
    if header.len() < 0x40 || &header[0..2] != b"MZ" {
        return false;
    }
    let Some(pe_off) = read_u32_le(&header, 0x3C).map(|v| v as usize) else {
        return false;
    };
    if header.get(pe_off..pe_off + 4) != Some(b"PE\0\0") {
        return false;
    }
    let Some(num_sections) = read_u16_le(&header, pe_off + 6).map(|v| v as usize) else {
        return false;
    };
    let Some(opt_size) = read_u16_le(&header, pe_off + 20).map(|v| v as usize) else {
        return false;
    };
    let opt_off = pe_off + 24;
    let Some(magic) = read_u16_le(&header, opt_off) else {
        return false;
    };
    // PE32 (0x10B): таблица директорий данных с opt_off + 96, PE32+ (0x20B): с opt_off + 112.
    // Таблица импорта — это DataDirectory[1] (смещение + 8).
    let dd_off = match magic {
        0x10B => opt_off + 96,
        0x20B => opt_off + 112,
        _ => return false,
    };
    let Some(import_rva) = read_u32_le(&header, dd_off + 8) else {
        return false;
    };
    if import_rva == 0 {
        return false;
    }

    let sec_off = opt_off + opt_size;
    let sec_end = sec_off.saturating_add(num_sections.saturating_mul(40));
    if sec_end > header.len() {
        if file.seek(SeekFrom::Start(0)).is_err() {
            return false;
        }
        header.resize(sec_end.min(65536), 0);
        if file.read(&mut header).is_err() {
            return false;
        }
    }

    let mut sections: Vec<(u32, u32, u32)> = Vec::with_capacity(num_sections);
    for i in 0..num_sections {
        let off = sec_off + i * 40;
        let (Some(vsize), Some(vaddr), Some(rsize), Some(rptr)) = (
            read_u32_le(&header, off + 8),
            read_u32_le(&header, off + 12),
            read_u32_le(&header, off + 16),
            read_u32_le(&header, off + 20),
        ) else {
            break;
        };
        let span = vsize.max(rsize);
        sections.push((vaddr, span, rptr));
    }

    let rva_to_offset = |rva: u32| -> Option<u64> {
        for &(vaddr, span, rptr) in &sections {
            if rva >= vaddr && rva < vaddr.saturating_add(span) {
                return Some((rptr as u64) + (rva - vaddr) as u64);
            }
        }
        None
    };

    let Some(import_file_off) = rva_to_offset(import_rva) else {
        return false;
    };
    if file.seek(SeekFrom::Start(import_file_off)).is_err() {
        return false;
    }
    let mut desc_buf = vec![0u8; 4096];
    let Ok(dn) = file.read(&mut desc_buf) else {
        return false;
    };
    desc_buf.truncate(dn);

    let mut imports_vulkan = false;
    let mut imports_dx = false;
    let mut name_buf = [0u8; 64];

    for idx in 0..(desc_buf.len() / 20) {
        let base = idx * 20;
        let Some(name_rva) = read_u32_le(&desc_buf, base + 12) else {
            break;
        };
        let Some(first_thunk) = read_u32_le(&desc_buf, base + 16) else {
            break;
        };
        if name_rva == 0 && first_thunk == 0 {
            break;
        }
        if name_rva == 0 {
            continue;
        }
        let Some(name_off) = rva_to_offset(name_rva) else {
            continue;
        };
        if file.seek(SeekFrom::Start(name_off)).is_err() {
            continue;
        }
        let Ok(rn) = file.read(&mut name_buf) else {
            continue;
        };
        let nul = name_buf[..rn].iter().position(|&b| b == 0).unwrap_or(rn);
        let dll = String::from_utf8_lossy(&name_buf[..nul]).to_ascii_lowercase();
        if dll == "vulkan-1.dll" {
            imports_vulkan = true;
        } else if matches!(dll.as_str(), "d3d12.dll" | "d3d11.dll" | "d3d9.dll") {
            imports_dx = true;
        }
    }

    imports_vulkan && !imports_dx
}

/// Определяет, использует ли игра графический API Vulkan (по бинарным признакам и импортам PE, с кэшем меток времени).
fn detect_vulkan_game(game_dir: &Path, selected_exe: Option<&Path>) -> bool {
    let kind = selected_exe
        .map(|p| format!("vk-{}", cache::key(p.to_string_lossy().as_bytes())))
        .unwrap_or_else(|| "vk".into());
    cache::analysis(cache::base(), game_dir, &kind, |stamps| {
        let mut complete = true;
        let found = scan_vulkan_game(game_dir, selected_exe, stamps, &mut complete);
        (found, complete)
    })
}

fn scan_vulkan_game(
    game_dir: &Path,
    selected_exe: Option<&Path>,
    stamps: &mut Vec<cache::Stamp>,
    complete: &mut bool,
) -> bool {
    if let Some(exe) = selected_exe {
        if let Some(stamp) = cache::stamp(exe) {
            stamps.push(stamp);
        } else {
            *complete = false;
        }
        if let Some(name) = exe.file_name().and_then(|n| n.to_str()) {
            let lower = name.to_ascii_lowercase();
            if lower.contains("vulkan")
                || lower.ends_with("_vk.exe")
                || lower.ends_with("x64vk.exe")
            {
                return true;
            }
        }
        if pe_imports_vulkan_only(exe) {
            return true;
        }
    }

    if !game_dir.is_dir() {
        return false;
    }
    for entry in WalkDir::new(game_dir)
        .max_depth(4)
        .into_iter()
        .filter_entry(|e| {
            if !e.file_type().is_dir() {
                return true;
            }
            let name = e.file_name().to_string_lossy().to_ascii_lowercase();
            name != "optiscaler"
                && !is_skipped_dir(&name)
                && !matches!(
                    name.as_str(),
                    "content"
                        | "paks"
                        | "movies"
                        | "saved"
                        | "localization"
                        | "audio"
                        | "sound"
                        | "textures"
                )
        })
    {
        let Ok(entry) = entry else {
            *complete = false;
            continue;
        };
        if entry.file_type().is_symlink() {
            continue;
        }
        if entry.file_type().is_dir()
            || entry
                .path()
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        {
            if let Some(stamp) = cache::stamp(entry.path()) {
                stamps.push(stamp);
            } else {
                *complete = false;
            }
        }
        if !entry.file_type().is_file() {
            continue;
        }
        let lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if lower == "vulkan-1.dll"
            || lower == "sl.vk.dll"
            || lower == "vk_swiftshader.dll"
            || lower.starts_with("ffx_backend_vk")
            || lower.starts_with("vklayer_")
            || (lower.ends_with(".exe")
                && (lower.contains("vulkan")
                    || lower.ends_with("_vk.exe")
                    || lower.ends_with("x64vk.exe")))
        {
            return true;
        }
        if lower.ends_with(".exe")
            && !is_skipped_exe(&lower)
            && entry
                .metadata()
                .map(|m| m.len() >= 256 * 1024)
                .unwrap_or(false)
            && pe_imports_vulkan_only(entry.path())
        {
            return true;
        }
    }

    false
}

/// Проверяет, содержит ли DLL-файл сигнатуру OptiScaler в UTF-8 или UTF-16LE
fn is_optiscaler_dll(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    let len = meta.len();
    if !(16 * 1024..=32 * 1024 * 1024).contains(&len) {
        return false;
    }
    let Ok(bytes) = fs::read(path) else {
        return false;
    };
    const SIG_ASCII: &[u8] = b"OptiScaler";
    const SIG_INI: &[u8] = b"optiscaler.ini";
    const SIG_UTF16: &[u8] = b"O\0p\0t\0i\0S\0c\0a\0l\0e\0r";
    bytes.windows(SIG_ASCII.len()).any(|w| w == SIG_ASCII)
        || bytes
            .windows(SIG_INI.len())
            .any(|w| w.eq_ignore_ascii_case(SIG_INI))
        || bytes.windows(SIG_UTF16.len()).any(|w| w == SIG_UTF16)
}

/// Определяет установленный proxy DLL OptiScaler в папке игры
fn detect_proxy_dll_in_dir(dir: &Path, manifest: Option<&OptiManifest>) -> Option<String> {
    if let Some(m) = manifest {
        if dir.join(&m.proxy_dll).is_file() {
            return Some(m.proxy_dll.clone());
        }
    }
    for candidate in SUPPORTED_PROXIES
        .iter()
        .chain(EXTRA_PROXY_CANDIDATES.iter())
    {
        let p = dir.join(candidate);
        if p.is_file() && is_optiscaler_dll(&p) {
            return Some((*candidate).to_string());
        }
    }
    let has_context = manifest.is_some()
        || dir.join(INI_FILE).is_file()
        || dir.join("optiscaler").join("plugins").is_dir()
        || dir.join("OptiScaler.dll").is_file()
        || dir.join("OptiScaler.log").is_file();
    if has_context {
        let existing: Vec<&str> = SUPPORTED_PROXIES
            .iter()
            .copied()
            .filter(|p| dir.join(p).is_file())
            .collect();
        if existing.len() == 1 {
            return Some(existing[0].to_string());
        }
    }
    manifest.map(|m| m.proxy_dll.clone())
}

/// Проверяет, присутствуют ли маркеры или файлы OptiScaler в указанной папке
fn has_optiscaler_markers_in_dir(dir: &Path) -> bool {
    dir.join(INI_FILE).is_file()
        || dir.join("OptiScaler.dll").is_file()
        || dir.join("OptiScaler.log").is_file()
        || dir
            .join("optiscaler")
            .join("plugins")
            .join(OPTIPATCHER_ASI_NAME)
            .is_file()
        || detect_mfg_status(dir).0
}

fn existing_foreign_proxies(dir: &Path, detected_proxy: Option<&str>) -> Vec<String> {
    let known_proxy = detected_proxy.map(|p| p.to_ascii_lowercase());
    let mut out = Vec::new();
    for proxy in SUPPORTED_PROXIES {
        if known_proxy.as_deref() == Some(*proxy) {
            continue;
        }
        let path = dir.join(proxy);
        if path.is_file() && !is_optiscaler_dll(&path) {
            out.push((*proxy).to_string());
        }
    }
    out
}

/// Возвращает все возможные каталоги установки custom/FakeMichau/dlssg (с учётом устаревших путей)
fn xefg_candidate_dirs(active_dir: &Path) -> [PathBuf; 5] {
    let custom = active_dir.join("optiscaler").join("custom");
    [
        custom.join("dlssg-to-xefg-vlck").join("dlssg"),
        custom.join("FakeMichau").join("dlssg"),
        custom.join("dlssg-to-xefg").join("dlssg"),
        custom.join("fake").join("michau").join("dlssg"),
        active_dir.to_path_buf(),
    ]
}

/// Проверяет наличие плагина MFG Unlocker и читает его версию из доступных маркеров
fn detect_mfg_status(active_dir: &Path) -> (bool, Option<String>) {
    let search_dirs = [
        active_dir.join("optiscaler").join("plugins"),
        active_dir.join("plugins"),
        active_dir.to_path_buf(),
    ];
    let mut installed = false;
    for dir in &search_dirs {
        if !dir.is_dir() {
            continue;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
            let is_asi_or_dll = lower.ends_with(".asi") || lower.ends_with(".dll");
            let is_mfg = lower.contains("mfgunlocker")
                || lower.contains("mfg-unlocker")
                || lower.contains("mfg_unlocker");
            if is_asi_or_dll && is_mfg {
                installed = true;
                break;
            }
        }
        if installed {
            break;
        }
    }

    let version = if installed {
        scene::installed_tag(active_dir).or_else(|| {
            search_dirs.iter().find_map(|d| {
                fs::read_to_string(d.join(".mfg-unlocker-version"))
                    .ok()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            })
        })
    } else {
        None
    };

    (installed, version)
}

/// Проверяет наличие dlssg-to-xefg, вариант и версию из canonical/legacy папок.
fn detect_xefg_status(active_dir: &Path) -> (bool, Option<String>, Option<String>) {
    let valarck_dll = active_dir.join(XEFG_VALARCK_DLL_DIR).join(XEFG_DLL_NAME);
    let fakemichau_dll = active_dir.join(XEFG_FAKEMICHAU_DIR).join(XEFG_DLL_NAME);
    let variant = if valarck_dll.is_file() {
        Some(XEFG_SOURCE_VALARCK.to_string())
    } else if fakemichau_dll.is_file() {
        Some(XEFG_SOURCE_FAKEMICHAU.to_string())
    } else {
        let candidates = xefg_candidate_dirs(active_dir);
        let mut found = candidates.iter().any(|d| d.join(XEFG_DLL_NAME).is_file());
        if !found {
            let opti_dir = active_dir.join("optiscaler");
            if opti_dir.is_dir() {
                found = WalkDir::new(&opti_dir)
                    .max_depth(5)
                    .into_iter()
                    .flatten()
                    .any(|e| {
                        e.file_type().is_file()
                            && e.file_name()
                                .to_string_lossy()
                                .eq_ignore_ascii_case(XEFG_DLL_NAME)
                    });
            }
        }
        found.then(|| "legacy".to_string())
    };
    let installed = variant.is_some();
    let version = if installed {
        xefg_candidate_dirs(active_dir).iter().find_map(|d| {
            [XEFG_VERSION_FILE, ".xefg-version"]
                .iter()
                .find_map(|marker| {
                    fs::read_to_string(d.join(marker))
                        .ok()
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                })
        })
    } else {
        None
    };
    (installed, version, variant)
}

/// Определяет, относится ли относительный путь манифеста к отдельным модулям FG
fn is_fg_module_rel_path(rel_str: &str) -> bool {
    let norm = rel_str.replace('\\', "/").to_ascii_lowercase();
    norm.ends_with("/mfgunlocker.asi")
        || norm == "mfgunlocker.asi"
        || norm.ends_with("/.mfg-unlocker-version")
        || norm == XEFG_DLL_NAME
        || norm.ends_with("/.dlssg-to-xefg-version")
        || norm.starts_with("optiscaler/custom/fakemichau/dlssg")
        || norm.starts_with("optiscaler/custom/dlssg-to-xefg-vlck")
        || norm.starts_with("optiscaler/custom/dlssg-to-xefg")
        || norm.starts_with("optiscaler/custom/fake/michau/dlssg")
}

/// Приводит код клавиши меню в игре к единому верхнему hex-формату (например `0x2D`)
pub(crate) fn normalize_shortcut_key(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "0x2D".to_string();
    }
    let lower = trimmed.to_ascii_lowercase();
    let named = match lower.as_str() {
        "insert" | "ins" => Some(0x2Du32),
        "home" => Some(0x24),
        "end" => Some(0x23),
        "delete" | "del" => Some(0x2E),
        "pageup" | "pgup" | "page up" => Some(0x21),
        "pagedown" | "pgdn" | "page down" => Some(0x22),
        "tilde" | "grave" | "~" => Some(0xC0),
        "rctrl" | "rightctrl" | "right ctrl" => Some(0xA3),
        "f1" => Some(0x70),
        "f2" => Some(0x71),
        "f3" => Some(0x72),
        "f4" => Some(0x73),
        "f5" => Some(0x74),
        "f6" => Some(0x75),
        "f7" => Some(0x76),
        "f8" => Some(0x77),
        "f9" => Some(0x78),
        "f10" => Some(0x79),
        "f11" => Some(0x7A),
        "f12" => Some(0x7B),
        _ => None,
    };
    if let Some(code) = named {
        return format!("0x{code:02X}");
    }
    if let Some(hex) = lower.strip_prefix("0x") {
        if let Ok(code) = u32::from_str_radix(hex.trim(), 16) {
            if code > 0 && code <= 0xFF {
                return format!("0x{code:02X}");
            }
        }
    }
    if lower.chars().all(|c| c.is_ascii_digit()) {
        if let Ok(code) = lower.parse::<u32>() {
            if code > 0 && code <= 0xFF {
                return format!("0x{code:02X}");
            }
        }
    }
    trimmed.to_string()
}

pub(crate) fn parse_optiscaler_ini(content: &str) -> OptiConfig {
    let mut config = OptiConfig::default();
    let mut section = String::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            section = trimmed[1..trimmed.len() - 1].trim().to_ascii_lowercase();
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let value = v.split([';', '#']).next().unwrap_or("").trim().to_string();
        if value.is_empty() {
            continue;
        }
        match (section.as_str(), key.as_str()) {
            ("spoofing", "dxgi") => {
                config.spoofing = value.to_ascii_lowercase();
            }
            ("menu", "shortcutkey") | ("menu", "menukey") => {
                config.shortcut_key = normalize_shortcut_key(&value);
            }
            ("menu", "overlaymenu") => {
                config.overlay_menu = !value.eq_ignore_ascii_case("false");
            }
            ("menu", "showfps") | ("overlay", "showfps") | ("menu", "fpsoverlay") => {
                config.show_fps = value.eq_ignore_ascii_case("true");
            }
            ("framegen", "enabled") => {
                config.fg_enabled = value.to_ascii_lowercase();
            }
            ("framegen", "fginput") => {
                config.fg_input = value.to_ascii_lowercase();
            }
            ("framegen", "fgoutput") => {
                config.fg_output = value.to_ascii_lowercase();
            }
            ("framegen", "fgnvngxreplacement") | ("framegen", "fgnvgx") => {
                config.fg_nvgx = match value.to_ascii_lowercase().as_str() {
                    "mfgunlocker" => "MFGUnlocker".to_string(),
                    "auto" => "auto".to_string(),
                    _ => value,
                };
            }
            ("plugins", "loadasiplugins") => {
                config.load_asi_plugins = value.eq_ignore_ascii_case("true");
            }
            ("log", "logtofile") => {
                config.log_to_file = value.eq_ignore_ascii_case("true");
            }
            _ => {}
        }
    }
    config.upscaler = "auto".to_string();
    config.gpu_preset = "auto".to_string();
    config
}

pub(crate) fn patch_optiscaler_ini(base_content: &str, config: &OptiConfig) -> String {
    let source = if base_content.trim().is_empty() {
        DEFAULT_OPTISCALER_INI
    } else {
        base_content
    };

    let spoofing_val = if config.spoofing.trim().is_empty() {
        "auto"
    } else {
        config.spoofing.trim()
    };
    let fg_enabled_val = if config.fg_enabled.trim().is_empty() {
        "auto"
    } else {
        config.fg_enabled.trim()
    };
    let fg_input_val = if config.fg_input.trim().is_empty() {
        "auto"
    } else {
        config.fg_input.trim()
    };
    let fg_output_val = if config.fg_output.trim().is_empty() {
        "auto"
    } else {
        config.fg_output.trim()
    };
    let fg_nvgx_val = if config.fg_nvgx.trim().is_empty() {
        "auto"
    } else {
        config.fg_nvgx.trim()
    };

    let mut desired: BTreeMap<&str, Vec<(&str, String)>> = BTreeMap::new();
    desired.insert(
        "Upscalers",
        vec![
            ("Dx12Upscaler", "auto".to_string()),
            ("Dx11Upscaler", "auto".to_string()),
            ("VulkanUpscaler", "auto".to_string()),
        ],
    );
    desired.insert("Spoofing", vec![("Dxgi", spoofing_val.to_string())]);
    desired.insert(
        "FrameGen",
        vec![
            ("Enabled", fg_enabled_val.to_string()),
            ("FGInput", fg_input_val.to_string()),
            ("FGOutput", fg_output_val.to_string()),
            ("FGNvngxReplacement", fg_nvgx_val.to_string()),
        ],
    );
    if config.load_asi_plugins {
        desired.insert("Plugins", vec![("LoadAsiPlugins", "true".to_string())]);
    }
    desired.insert(
        "Menu",
        vec![
            (
                "OverlayMenu",
                if config.overlay_menu { "true" } else { "false" }.to_string(),
            ),
            ("ShortcutKey", normalize_shortcut_key(&config.shortcut_key)),
            (
                "ShowFps",
                if config.show_fps { "true" } else { "false" }.to_string(),
            ),
        ],
    );
    desired.insert(
        "Log",
        vec![(
            "LogToFile",
            if config.log_to_file { "true" } else { "false" }.to_string(),
        )],
    );

    patch_ini_fields(source, desired)
}

/// Точечно обновляет указанные ключи в секциях OptiScaler.ini, сохраняя остальной файл и удаляя BOM.
pub(super) fn patch_ini_fields(
    source: &str,
    desired: BTreeMap<&str, Vec<(&str, String)>>,
) -> String {
    let mut applied: HashSet<(String, String)> = HashSet::new();
    let mut output: Vec<String> = Vec::new();
    let mut current_section = String::new();

    let flush_missing = |section_name: &str,
                         desired: &BTreeMap<&str, Vec<(&str, String)>>,
                         applied: &mut HashSet<(String, String)>,
                         output: &mut Vec<String>| {
        for (sec, entries) in desired {
            if sec.eq_ignore_ascii_case(section_name) {
                for (key, val) in entries {
                    let marker = (sec.to_ascii_lowercase(), key.to_ascii_lowercase());
                    if !applied.contains(&marker) {
                        output.push(format!("{key}={val}"));
                        applied.insert(marker);
                    }
                }
            }
        }
    };

    for line in source.lines() {
        let trimmed = line.trim_start_matches('\u{feff}').trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if !current_section.is_empty() {
                flush_missing(&current_section, &desired, &mut applied, &mut output);
            }
            current_section = trimmed[1..trimmed.len() - 1].trim().to_string();
            output.push(line.to_string());
            continue;
        }
        if !trimmed.is_empty() && !trimmed.starts_with(';') && !trimmed.starts_with('#') {
            if let Some((k, _)) = trimmed.split_once('=') {
                let key_trim = k.trim();
                let mut replaced = false;
                for (sec, entries) in &desired {
                    if sec.eq_ignore_ascii_case(&current_section) {
                        for (target_key, val) in entries {
                            if target_key.eq_ignore_ascii_case(key_trim) {
                                output.push(format!("{key_trim}={val}"));
                                applied.insert((
                                    sec.to_ascii_lowercase(),
                                    target_key.to_ascii_lowercase(),
                                ));
                                replaced = true;
                                break;
                            }
                        }
                    }
                    if replaced {
                        break;
                    }
                }
                if replaced {
                    continue;
                }
            }
        }
        output.push(line.to_string());
    }

    if !current_section.is_empty() {
        flush_missing(&current_section, &desired, &mut applied, &mut output);
    }

    for (sec, entries) in &desired {
        let missing: Vec<(&str, &String)> = entries
            .iter()
            .filter(|(k, _)| !applied.contains(&(sec.to_ascii_lowercase(), k.to_ascii_lowercase())))
            .map(|(k, v)| (*k, v))
            .collect();
        if !missing.is_empty() {
            if !output.last().is_some_and(|l| l.is_empty()) {
                output.push(String::new());
            }
            output.push(format!("[{sec}]"));
            for (k, v) in missing {
                output.push(format!("{k}={v}"));
            }
        }
    }

    let mut joined = output.join("\r\n");
    if !joined.ends_with("\r\n") {
        joined.push_str("\r\n");
    }
    joined
}

pub(crate) fn inspect_game_impl(input_path: &str) -> Result<OptiInspectResult, String> {
    inspect_game_with_exe_impl(input_path, None)
}

// Лаунчер, его версионная папка обновления и UE-загрузчик — отдельные процессы,
// не связанные с рендером. Идём только по известной раскладке клиента.
fn silver_palace_client(input: &Path) -> Option<(PathBuf, PathBuf)> {
    let mut root = input;
    if input.is_file() {
        let name = input.file_name()?.to_str()?.to_ascii_lowercase();
        root = input.parent()?;
        match name.as_str() {
            "silverpalacelauncherglobal.exe" => {
                let version = root.file_name()?.to_str()?;
                if version
                    .split('.')
                    .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
                {
                    root = root.parent()?;
                }
            }
            "launcher.exe" | "silverpalaceclient.exe" => {}
            _ => return None,
        }
    }
    let client = Path::new("SilverPalace/Binaries/Win64/SilverPalaceClient-Win64-Shipping.exe");
    let dir = if root.join("Launcher.exe").is_file()
        && root
            .file_name()?
            .eq_ignore_ascii_case("SilverPalaceLauncherGlobal")
    {
        root.join("Silver Palace")
    } else {
        root.to_path_buf()
    };
    let exe = dir.join(client);
    (exe.is_file() && dir.join("SilverPalaceClient.exe").is_file()).then_some((dir, exe))
}

pub(crate) fn inspect_game_with_exe_impl(
    input_path: &str,
    selected_exe_override: Option<&str>,
) -> Result<OptiInspectResult, String> {
    let raw = PathBuf::from(input_path.trim());
    if !raw.exists() {
        return Err("Указанный путь не существует".into());
    }

    let (game_dir, explicit_exe) = if let Some((dir, client)) = silver_palace_client(&raw) {
        (dir, Some(client))
    } else if raw.is_file() {
        let parent = raw
            .parent()
            .ok_or("Не удалось определить папку выбранного EXE")?
            .to_path_buf();
        (parent, Some(raw))
    } else {
        (raw, None)
    };

    let mut scored: Vec<(i64, OptiExeCandidate)> = Vec::new();
    for entry in WalkDir::new(&game_dir)
        .max_depth(6)
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 0 || !e.file_type().is_dir() {
                return true;
            }
            let name = e.file_name().to_string_lossy().to_ascii_lowercase();
            !is_skipped_dir(&name)
                && !matches!(
                    name.as_str(),
                    "support"
                        | "installscript"
                        | "directxredist"
                        | "vcredist"
                        | "optiscaler"
                        | "crashreports"
                        | "dotnetredist"
                        | "_installer"
                )
        })
        .flatten()
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        {
            continue;
        }
        let file_name = entry.file_name().to_string_lossy();
        if explicit_exe.as_deref() != Some(path) && is_skipped_exe(&file_name) {
            continue;
        }
        let Some(install_dir) = path.parent() else {
            continue;
        };
        let rel = path
            .strip_prefix(&game_dir)
            .unwrap_or(path)
            .to_string_lossy()
            .to_string();
        let manifest = read_manifest(install_dir);
        let detected_proxy = detect_proxy_dll_in_dir(install_dir, manifest.as_ref());
        let has_opti = manifest.is_some()
            || has_optiscaler_markers_in_dir(install_dir)
            || detected_proxy.is_some();
        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        let mut s = score_exe(&game_dir, &rel, size, has_opti);
        if unity::game(path) {
            s += 20_000;
        }
        if explicit_exe.as_deref() == Some(path) {
            s += 50_000;
        }
        let candidate = OptiExeCandidate {
            path: display_path(path),
            relative_path: rel,
            install_dir: display_path(install_dir),
            has_optiscaler: has_opti,
            installed_version: manifest.as_ref().map(|m| m.version.clone()),
            installed_proxy: detected_proxy.clone(),
            existing_proxies: existing_foreign_proxies(install_dir, detected_proxy.as_deref()),
        };
        scored.push((s, candidate));
    }

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.path.cmp(&b.1.path)));
    let mut exes: Vec<OptiExeCandidate> = scored.into_iter().map(|(_, c)| c).collect();

    // Для игр на Unreal Engine с настоящим Win64/WinGDK Shipping EXE убираем корневые загрузчики,
    // если пользователь не выбрал такой файл вручную и в нём ещё не установлен OptiScaler.
    let has_ue_shipping = exes.iter().any(|e| {
        let l = e.relative_path.to_ascii_lowercase();
        l.ends_with("-win64-shipping.exe") || l.ends_with("-wingdk-shipping.exe")
    });
    if has_ue_shipping {
        let explicit_str = explicit_exe.as_ref().map(|p| display_path(p));
        let filtered: Vec<OptiExeCandidate> = exes
            .iter()
            .filter(|e| {
                if explicit_str.as_deref() == Some(e.path.as_str()) || e.has_optiscaler {
                    return true;
                }
                let is_root_stub = !e.relative_path.contains(['\\', '/']);
                !is_root_stub
            })
            .cloned()
            .collect();
        if !filtered.is_empty() {
            exes = filtered;
        }
    }

    let selected = selected_exe_override
        .and_then(|wanted| {
            let clean = wanted.trim();
            exes.iter()
                .find(|e| e.path.eq_ignore_ascii_case(clean))
                .cloned()
        })
        .or_else(|| exes.first().cloned());
    let engine = if selected
        .as_ref()
        .is_some_and(|e| unity::directory(Path::new(&e.install_dir)))
    {
        "Unity".into()
    } else {
        detect_engine(&game_dir, &exes)
    };
    let selected_exe_path = selected.as_ref().map(|e| PathBuf::from(&e.path));
    let detected_upscalers = match selected_exe_path.as_deref() {
        Some(exe) => detect_upscalers_deep(&game_dir, exe),
        None => detect_upscalers(&game_dir),
    };
    let is_vulkan = detect_vulkan_game(&game_dir, selected_exe_path.as_deref());

    let active_dir = selected
        .as_ref()
        .map(|e| PathBuf::from(&e.install_dir))
        .unwrap_or_else(|| game_dir.clone());
    let manifest = read_manifest(&active_dir);
    let detected_proxy = detect_proxy_dll_in_dir(&active_dir, manifest.as_ref());
    let ini_path = active_dir.join(INI_FILE);
    let raw_ini =
        fs::read_to_string(&ini_path).unwrap_or_else(|_| DEFAULT_OPTISCALER_INI.to_string());
    let config = parse_optiscaler_ini(&raw_ini);
    let (mfg_unlocker_installed, mfg_unlocker_version) = detect_mfg_status(&active_dir);
    let (xefg_installed, xefg_version, xefg_variant) = detect_xefg_status(&active_dir);
    let installed = manifest.is_some()
        || has_optiscaler_markers_in_dir(&active_dir)
        || detected_proxy.is_some();
    let plugins_dir = active_dir.join("optiscaler").join("plugins");
    let has_fg_asi = plugins_dir.is_dir()
        && fs::read_dir(&plugins_dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| {
                let path = e.path();
                let is_asi = path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("asi"));
                let is_bundled_patcher = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case(OPTIPATCHER_ASI_NAME));
                is_asi && !is_bundled_patcher && !is_legacy_babaneural(&path)
            });
    let fg_plugins_installed = mfg_unlocker_installed
        || xefg_installed
        || has_fg_asi
        || active_dir.join("dlssg_to_fsr3_amd_is_better.dll").is_file()
        || active_dir.join("dlss-enabler-headless.dll").is_file();

    let game_name = game_dir
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| display_path(&game_dir));

    Ok(OptiInspectResult {
        profile: if installed || engine == "Unity" || !detected_upscalers.is_empty() {
            Some(Profile::select(
                engine == "Unity",
                manifest
                    .as_ref()
                    .is_some_and(|m| m.channel == scene::CHANNEL),
            ))
        } else {
            None
        },
        game_dir: display_path(&game_dir),
        game_name,
        engine,
        selected_exe: selected.map(|s| s.path),
        exes,
        detected_upscalers,
        scene_feed_available: false,
        is_vulkan,
        installed,
        managed: manifest.is_some(),
        installed_version: manifest.as_ref().map(|m| m.version.clone()),
        installed_channel: manifest.as_ref().map(|m| m.channel.clone()),
        installed_proxy: detected_proxy,
        fg_plugins_installed,
        bridge_version: manifest.as_ref().and_then(|m| m.bridge_version.clone()),
        unity_bridge_installed: plugins_dir.join("UnityUpscalerBridge.asi").is_file()
            && plugins_dir.join("UnityUpscalerBridge.ini").is_file(),
        mfg_unlocker_installed,
        mfg_unlocker_version,
        xefg_installed,
        xefg_version,
        xefg_variant,
        config,
        raw_ini,
    })
}

/// Читает версии установленных аддонов MFG Unlocker и dlssg-to-xefg в папке установки.
fn read_addon_versions_in_dir(
    install_dir: &Path,
) -> (Option<String>, Option<String>, Option<String>) {
    let (_, mfg_version) = detect_mfg_status(install_dir);
    let (_, xefg_version, xefg_variant) = detect_xefg_status(install_dir);
    (mfg_version, xefg_version, xefg_variant)
}

fn scan_badges_impl(game_dirs: &[String]) -> Vec<OptiGameBadge> {
    crate::http_pool::parallel_map(game_dirs, 4, |dir_str| {
        let root = Path::new(dir_str);
        let mut found_manifest: Option<(OptiManifest, PathBuf)> = None;
        let mut found_unmanaged_dir: Option<PathBuf> = None;
        let mut upscalers = if root.is_dir() {
            detect_upscaler_tags(root)
        } else {
            Vec::new()
        };
        let is_vulkan = detect_vulkan_game(root, None);
        if root.is_dir() {
            for entry in WalkDir::new(root)
                .max_depth(5)
                .into_iter()
                .filter_entry(|e| {
                    !e.file_type().is_dir() || !is_skipped_dir(&e.file_name().to_string_lossy())
                })
                .flatten()
            {
                if !entry.file_type().is_file() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy();
                if (name.eq_ignore_ascii_case("UnityPlayer.dll")
                    || (name.to_ascii_lowercase().ends_with(".exe") && unity::game(entry.path())))
                    && !upscalers.iter().any(|v| v == "Unity")
                {
                    upscalers.push("Unity".into());
                }
                if name.eq_ignore_ascii_case(MANIFEST_FILE) {
                    let dir = entry.path().parent().unwrap_or(root);
                    if let Some(m) = read_manifest(dir) {
                        if unity::directory(dir) && !upscalers.iter().any(|v| v == "Unity") {
                            upscalers.push("Unity".into());
                        }
                        found_manifest = Some((m, dir.to_path_buf()));
                        break;
                    }
                } else if (name.eq_ignore_ascii_case(INI_FILE)
                    || name.eq_ignore_ascii_case("OptiScaler.dll")
                    || name.eq_ignore_ascii_case(OPTIPATCHER_ASI_NAME)
                    || name.eq_ignore_ascii_case("MFGUnlocker.asi"))
                    && found_unmanaged_dir.is_none()
                {
                    let mut dir = entry.path().parent().map(|p| p.to_path_buf());
                    if (name.eq_ignore_ascii_case(OPTIPATCHER_ASI_NAME)
                        || name.eq_ignore_ascii_case("MFGUnlocker.asi"))
                        && entry
                            .path()
                            .to_string_lossy()
                            .to_ascii_lowercase()
                            .contains("optiscaler\\plugins")
                    {
                        dir = entry
                            .path()
                            .parent()
                            .and_then(|p| p.parent())
                            .and_then(|p| p.parent())
                            .map(|p| p.to_path_buf());
                    }
                    found_unmanaged_dir = dir;
                }
            }
        }
        let mut scene_feed_available = false;
        if upscalers.is_empty() && found_manifest.is_none() && found_unmanaged_dir.is_none() {
            if let Ok(game) = scene::inspect(dir_str, None) {
                scene_feed_available = game.scene_feed_available;
                upscalers = game.detected_upscalers;
            }
        }
        if let Some((m, install_dir)) = found_manifest {
            let (mfg_version, xefg_version, xefg_variant) =
                read_addon_versions_in_dir(&install_dir);
            OptiGameBadge {
                bridge_version: m.bridge_version.clone(),
                scene_feed_disabled: m.channel == scene::CHANNEL
                    && smart_menu::ensure_active(&install_dir, &m).is_err(),
                scene_feed_available,
                game_dir: dir_str.clone(),
                installed: true,
                version: Some(m.version),
                channel: Some(m.channel),
                proxy_dll: Some(m.proxy_dll),
                mfg_version,
                xefg_version,
                xefg_variant,
                upscalers,
                is_vulkan,
            }
        } else if let Some(install_dir) = found_unmanaged_dir {
            let detected_proxy = detect_proxy_dll_in_dir(&install_dir, None);
            let (mfg_version, xefg_version, xefg_variant) =
                read_addon_versions_in_dir(&install_dir);
            OptiGameBadge {
                bridge_version: None,
                scene_feed_disabled: false,
                scene_feed_available,
                game_dir: dir_str.clone(),
                installed: true,
                version: None,
                channel: None,
                proxy_dll: detected_proxy,
                mfg_version,
                xefg_version,
                xefg_variant,
                upscalers,
                is_vulkan,
            }
        } else {
            OptiGameBadge {
                bridge_version: None,
                scene_feed_disabled: false,
                scene_feed_available,
                game_dir: dir_str.clone(),
                installed: false,
                version: None,
                channel: None,
                proxy_dll: None,
                mfg_version: None,
                xefg_version: None,
                xefg_variant: None,
                upscalers,
                is_vulkan,
            }
        }
    })
}

fn parse_content_range_total(header: &str) -> Option<u64> {
    let (_, total) = header.trim().rsplit_once('/')?;
    total.trim().parse::<u64>().ok()
}

#[allow(clippy::too_many_arguments)]
fn download_archive_single(
    client: &reqwest::blocking::Client,
    url: &str,
    dest: &Path,
    parent: &Path,
    app: Option<&AppHandle>,
    label: &str,
    expected_sha256: &str,
    expected_size: Option<u64>,
) -> Result<(), String> {
    let expected = crate::download::normalize_sha256(expected_sha256)
        .ok_or("Некорректная ожидаемая SHA-256 архива")?;
    let mut response = client
        .get(url)
        .header("Accept-Encoding", "identity")
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Ошибка загрузки архива OptiScaler: {e}"))?;

    let expected_total = response
        .content_length()
        .filter(|length| *length > 0)
        .or(expected_size)
        .unwrap_or(0);
    if expected_total > MAX_ARCHIVE_BYTES {
        return Err("Размер архива OptiScaler превышает 160 МБ".into());
    }
    if let (Some(expected_size), true) = (expected_size, expected_total > 0) {
        if expected_total != expected_size {
            return Err("Размер архива не совпадает с данными GitHub".into());
        }
    }

    let mut temp = tempfile::NamedTempFile::new_in(parent)
        .map_err(|e| format!("Не удалось создать временный файл загрузки: {e}"))?;
    let mut total: u64 = 0;
    let mut buf = [0u8; 64 * 1024];
    let started = Instant::now();
    let mut last_emit = Instant::now() - Duration::from_secs(1);

    loop {
        check_cancelled()?;
        let read = response
            .read(&mut buf)
            .map_err(|e| format!("Ошибка чтения потока загрузки: {e}"))?;
        if read == 0 {
            break;
        }
        total += read as u64;
        if total > MAX_ARCHIVE_BYTES {
            return Err("Размер архива OptiScaler превышает 160 МБ".into());
        }
        temp.write_all(&buf[..read])
            .map_err(|e| format!("Ошибка записи архива: {e}"))?;

        if last_emit.elapsed() >= Duration::from_millis(120) {
            let elapsed = started.elapsed().as_secs_f64().max(0.05);
            emit_progress(
                app,
                "download",
                format!("Загрузка {label}…"),
                total,
                expected_total,
                total as f64 / elapsed,
            );
            last_emit = Instant::now();
        }
    }
    check_cancelled()?;
    if let Some(expected_size) = expected_size {
        if total != expected_size {
            return Err("Размер скачанного архива не совпадает с ожидаемым".into());
        }
    }
    let elapsed = started.elapsed().as_secs_f64().max(0.05);
    emit_progress(
        app,
        "download",
        format!("Загрузка {label} завершена"),
        total,
        expected_total.max(total),
        total as f64 / elapsed,
    );

    temp.as_file()
        .sync_all()
        .map_err(|e| format!("Ошибка синхронизации архива на диск: {e}"))?;
    let actual = crate::durable::hash_file(temp.path())?;
    if actual != expected {
        return Err("SHA-256 архива не совпадает с GitHub".into());
    }
    temp.persist(dest)
        .map_err(|e| format!("Не удалось сохранить архив в кэш: {e}"))?;
    crate::download::write_sha256_sidecar(dest, &expected)?;
    Ok(())
}

fn write_all_at_offset(file: &fs::File, mut offset: u64, mut data: &[u8]) -> Result<(), String> {
    while !data.is_empty() {
        #[cfg(windows)]
        let written = {
            use std::os::windows::fs::FileExt;
            file.seek_write(data, offset)
                .map_err(|e| format!("Ошибка записи сегмента загрузки: {e}"))?
        };
        #[cfg(unix)]
        let written = {
            use std::os::unix::fs::FileExt;
            file.write_at(data, offset)
                .map_err(|e| format!("Ошибка записи сегмента загрузки: {e}"))?
        };
        if written == 0 {
            return Err("Не удалось записать данные на диск".into());
        }
        offset += written as u64;
        data = &data[written..];
    }
    Ok(())
}

fn download_archive(
    url: &str,
    dest: &Path,
    app: Option<&AppHandle>,
    label: &str,
    expected_sha256: &str,
    expected_size: Option<u64>,
) -> Result<(), String> {
    check_cancelled()?;
    if !is_allowed_download_url(url) {
        return Err("Недопустимый URL загрузки OptiScaler".into());
    }
    let expected = crate::download::normalize_sha256(expected_sha256)
        .ok_or("Некорректная ожидаемая SHA-256 архива")?;
    if expected_size.is_some_and(|size| size == 0 || size > MAX_ARCHIVE_BYTES) {
        return Err("Недопустимый ожидаемый размер архива".into());
    }
    let parent = dest.parent().ok_or("Некорректный путь кэша архива")?;
    fs::create_dir_all(parent).map_err(|e| format!("Не удалось создать папку кэша: {e}"))?;

    emit_progress(
        app,
        "download",
        format!("Подключение к GitHub ({label})…"),
        0,
        0,
        0.0,
    );

    let client = crate::http_pool::download_client()?.clone();

    let probe = client
        .get(url)
        .header("Range", "bytes=0-0")
        .header("Accept-Encoding", "identity")
        .send();

    let (resolved_url, total_size) = match probe {
        Ok(resp) if resp.status() == reqwest::StatusCode::PARTIAL_CONTENT => {
            let final_url = resp.url().to_string();
            let total = resp
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|h| h.to_str().ok())
                .and_then(parse_content_range_total)
                .unwrap_or(0);
            (final_url, total)
        }
        _ => (String::new(), 0),
    };

    if let Some(expected_size) = expected_size {
        if total_size > 0 && total_size != expected_size {
            return Err("Размер архива не совпадает с данными GitHub".into());
        }
    }
    // Если сервер не сообщил полный размер, берём ожидаемый размер ассета для прогресса и проверки
    let total_size = if total_size > 0 {
        total_size
    } else {
        expected_size.unwrap_or(0)
    };

    if !(PARALLEL_MIN_BYTES..=MAX_ARCHIVE_BYTES).contains(&total_size)
        || !is_allowed_download_url(&resolved_url)
    {
        return download_archive_single(
            &client,
            url,
            dest,
            parent,
            app,
            label,
            &expected,
            expected_size,
        );
    }

    let final_file = tempfile::NamedTempFile::new_in(parent)
        .map_err(|e| format!("Не удалось создать файл загрузки: {e}"))?;
    final_file
        .as_file()
        .set_len(total_size)
        .map_err(|e| format!("Не удалось зарезервировать место для архива: {e}"))?;

    let mut chunks: Vec<(u64, u64)> = Vec::new();
    let mut offset = 0u64;
    while offset < total_size {
        let end = (offset + PARALLEL_CHUNK_BYTES - 1).min(total_size - 1);
        chunks.push((offset, end));
        offset = end + 1;
    }

    let next_chunk = AtomicUsize::new(0);
    let failed = AtomicBool::new(false);
    let downloaded = AtomicU64::new(0);
    let started = Instant::now();
    // Сглаженный расчёт скорости загрузки: (время события, время замера, байты замера, скорость)
    let progress_state = Mutex::new((
        Instant::now() - Duration::from_secs(1),
        Instant::now(),
        0u64,
        0.0f64,
    ));

    let worker_count = PARALLEL_WORKERS.min(chunks.len());
    let worker_client = http_client(45)?;
    let generation = current_generation();

    let results: Vec<Result<(), String>> = std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(worker_count);
        for _ in 0..worker_count {
            let client_ref = &worker_client;
            let url_ref = &resolved_url;
            let chunks_ref = &chunks;
            let next_ref = &next_chunk;
            let failed_ref = &failed;
            let downloaded_ref = &downloaded;
            let progress_ref = &progress_state;
            let file_ref = final_file.as_file();
            handles.push(scope.spawn(move || -> Result<(), String> {
                let _token = InstallToken::enter(generation);
                let mut buf = [0u8; 64 * 1024];
                loop {
                    check_cancelled()?;
                    if failed_ref.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    let idx = next_ref.fetch_add(1, Ordering::Relaxed);
                    if idx >= chunks_ref.len() {
                        return Ok(());
                    }
                    let (start, end) = chunks_ref[idx];
                    let expected = end - start + 1;

                    let mut attempt = 0u8;
                    let mut chunk_ok = false;
                    let mut last_err = String::new();
                    while attempt < 3 && !chunk_ok {
                        attempt += 1;
                        check_cancelled()?;
                        let mut got = 0u64;
                        let resp_res = client_ref
                            .get(url_ref)
                            .header("Range", format!("bytes={start}-{end}"))
                            .header("Accept-Encoding", "identity")
                            .send()
                            .and_then(|r| r.error_for_status());
                        let mut resp = match resp_res {
                            Ok(r) if r.status() == reqwest::StatusCode::PARTIAL_CONTENT => r,
                            Ok(_) => {
                                last_err = "Сервер не вернул диапазон байтов".into();
                                continue;
                            }
                            Err(e) => {
                                last_err = format!("Ошибка сегмента: {e}");
                                continue;
                            }
                        };

                        let mut write_pos = start;
                        let mut io_failed = false;
                        loop {
                            check_cancelled()?;
                            if failed_ref.load(Ordering::Relaxed) {
                                return Ok(());
                            }
                            match resp.read(&mut buf) {
                                Ok(0) => break,
                                Ok(read) => {
                                    write_all_at_offset(file_ref, write_pos, &buf[..read])?;
                                    write_pos += read as u64;
                                    got += read as u64;
                                    let agg = downloaded_ref
                                        .fetch_add(read as u64, Ordering::Relaxed)
                                        + read as u64;
                                    if let Ok(mut guard) = progress_ref.try_lock() {
                                        let now = Instant::now();
                                        if now.duration_since(guard.0) >= Duration::from_millis(120)
                                        {
                                            let dt = now.duration_since(guard.1).as_secs_f64();
                                            let speed = if dt >= 0.45 {
                                                let inst = agg.saturating_sub(guard.2) as f64 / dt;
                                                let smooth = if guard.3 > 0.0 {
                                                    guard.3 * 0.45 + inst * 0.55
                                                } else {
                                                    inst
                                                };
                                                guard.1 = now;
                                                guard.2 = agg;
                                                guard.3 = smooth;
                                                smooth
                                            } else if guard.3 > 0.0 {
                                                guard.3
                                            } else {
                                                agg as f64
                                                    / started.elapsed().as_secs_f64().max(0.05)
                                            };
                                            emit_progress(
                                                app,
                                                "download",
                                                format!(
                                                    "Загрузка {label} ({worker_count} потоков)…"
                                                ),
                                                agg.min(total_size),
                                                total_size,
                                                speed,
                                            );
                                            guard.0 = now;
                                        }
                                    }
                                }
                                Err(e) => {
                                    last_err = format!("Сбой чтения сегмента: {e}");
                                    io_failed = true;
                                    break;
                                }
                            }
                        }
                        if !io_failed && got == expected {
                            chunk_ok = true;
                        } else if got > 0 {
                            // Откатываем счётчик скачанных байт при повторной попытке сегмента
                            downloaded_ref.fetch_sub(
                                got.min(downloaded_ref.load(Ordering::Relaxed)),
                                Ordering::Relaxed,
                            );
                        }
                    }

                    if !chunk_ok {
                        failed_ref.store(true, Ordering::Relaxed);
                        return Err(last_err);
                    }
                }
            }));
        }
        handles
            .into_iter()
            .map(|h| {
                h.join()
                    .unwrap_or_else(|_| Err("Поток загрузки аварийно завершился".into()))
            })
            .collect()
    });

    check_cancelled()?;
    if results.into_iter().any(|r| r.is_err()) {
        drop(final_file);
        return download_archive_single(
            &client,
            url,
            dest,
            parent,
            app,
            label,
            &expected,
            expected_size,
        );
    }
    if let Some(expected_size) = expected_size {
        if total_size != expected_size {
            return Err("Размер скачанного архива не совпадает с ожидаемым".into());
        }
    }

    let elapsed = started.elapsed().as_secs_f64().max(0.05);
    emit_progress(
        app,
        "download",
        format!("Загрузка {label} завершена"),
        total_size,
        total_size,
        total_size as f64 / elapsed,
    );

    final_file
        .as_file()
        .sync_all()
        .map_err(|e| format!("Ошибка синхронизации архива на диск: {e}"))?;
    let actual = crate::durable::hash_file(final_file.path())?;
    if actual != expected {
        return Err("SHA-256 архива не совпадает с GitHub".into());
    }
    final_file
        .persist(dest)
        .map_err(|e| format!("Не удалось сохранить архив в кэш: {e}"))?;
    crate::download::write_sha256_sidecar(dest, &expected)?;
    Ok(())
}

fn copy_tree_files(src_root: &Path, dst_root: &Path) -> Result<(), String> {
    for entry in WalkDir::new(src_root).follow_links(false) {
        let entry = entry.map_err(|e| e.to_string())?;
        let rel = entry
            .path()
            .strip_prefix(src_root)
            .map_err(|e| e.to_string())?;
        if rel.as_os_str().is_empty() {
            continue;
        }
        if !is_safe_relative_path(rel) {
            return Err("Недопустимый путь в архиве".into());
        }
        let target = dst_root.join(rel);
        if entry.file_type().is_dir() {
            fs::create_dir_all(&target).map_err(|e| e.to_string())?;
        } else if entry.file_type().is_file() {
            crate::durable::copy_fast(entry.path(), &target)?;
        } else {
            return Err("Ссылки в архиве запрещены".into());
        }
    }
    Ok(())
}

fn ensure_local_streamline_dir(
    base_dir: &Path,
    app: Option<&AppHandle>,
) -> Result<PathBuf, String> {
    let opti_root = base_dir.join("optiscaler");
    let streamline_dir = opti_root.join("streamline");
    if streamline_dir.join("sl.interposer.dll").is_file()
        && streamline_dir.join("nvngx_dlss.dll").is_file()
    {
        return Ok(streamline_dir);
    }

    fs::create_dir_all(&opti_root)
        .map_err(|e| format!("Не удалось создать папку кэша streamline: {e}"))?;
    let zip_path = opti_root.join("streamline.zip");
    let meta = resolve_fixed_asset_meta(
        STREAMLINE_ARCHIVE_URL,
        "streamline.zip",
        &zip_path,
        base_dir,
    )?;
    ensure_archive_cached(
        STREAMLINE_ARCHIVE_URL,
        &zip_path,
        app,
        "streamline.zip",
        &meta,
    )?;

    check_cancelled()?;
    emit_progress(
        app,
        "extract",
        "Распаковка архива streamline.zip…",
        0,
        0,
        0.0,
    );

    let staging = tempfile::Builder::new()
        .prefix(".streamline-")
        .tempdir_in(&opti_root)
        .map_err(|e| format!("Не удалось создать папку распаковки streamline: {e}"))?;
    crate::archive_policy::zip_extract(&zip_path, staging.path(), None)?;
    crate::archive_policy::validate_tree(staging.path())?;
    let mut source = None;
    for entry in WalkDir::new(staging.path())
        .max_depth(4)
        .into_iter()
        .flatten()
    {
        if entry.file_type().is_file()
            && entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case("sl.interposer.dll")
        {
            if let Some(parent) = entry.path().parent() {
                if parent.join("nvngx_dlss.dll").is_file() {
                    source = Some(parent.to_path_buf());
                    break;
                }
            }
        }
    }
    let source =
        source.ok_or("В архиве streamline.zip не найдены sl.interposer.dll и nvngx_dlss.dll")?;
    if streamline_dir.exists() {
        let meta = fs::symlink_metadata(&streamline_dir).map_err(|e| e.to_string())?;
        if crate::safe_path::is_link(&meta) || !meta.is_dir() {
            return Err("Недопустимая папка кэша streamline".into());
        }
        fs::remove_dir_all(&streamline_dir)
            .map_err(|e| format!("Не удалось обновить папку кэша streamline: {e}"))?;
    }
    if fs::rename(&source, &streamline_dir).is_err() {
        fs::create_dir_all(&streamline_dir).map_err(|e| e.to_string())?;
        copy_tree_files(&source, &streamline_dir)?;
    }
    let _ = fs::remove_file(&zip_path);
    let _ = fs::remove_file(crate::download::sha256_sidecar_path(&zip_path));
    Ok(streamline_dir)
}

/// Скачивает (при отсутствии в кэше) и распаковывает библиотеку Intel XeSS Frame Generation (libxess_fg.dll).
fn ensure_local_libxess_fg_file(
    base_dir: &Path,
    app: Option<&AppHandle>,
) -> Result<PathBuf, String> {
    let opti_root = base_dir.join("optiscaler");
    let cache_dir = opti_root.join("libxess_fg");
    let cached_dll = cache_dir.join("libxess_fg.dll");
    if cached_dll.is_file() {
        let size = fs::metadata(&cached_dll).map_err(|e| e.to_string())?.len();
        if size > 0 && size <= 128 * 1024 * 1024 {
            return Ok(cached_dll);
        }
    }

    fs::create_dir_all(&opti_root)
        .map_err(|e| format!("Не удалось создать папку кэша libxess_fg: {e}"))?;
    let zip_path = opti_root.join("libxess_fg.zip");
    let meta = resolve_fixed_asset_meta(
        LIBXESS_FG_ARCHIVE_URL,
        "libxess_fg.zip",
        &zip_path,
        base_dir,
    )?;
    ensure_archive_cached(
        LIBXESS_FG_ARCHIVE_URL,
        &zip_path,
        app,
        "libxess_fg.zip",
        &meta,
    )?;

    check_cancelled()?;
    emit_progress(
        app,
        "extract",
        "Распаковка архива libxess_fg.zip…",
        0,
        0,
        0.0,
    );

    let staging = tempfile::Builder::new()
        .prefix(".libxess-")
        .tempdir_in(&opti_root)
        .map_err(|e| format!("Не удалось создать папку распаковки libxess_fg: {e}"))?;
    crate::archive_policy::zip_extract(&zip_path, staging.path(), None)?;
    crate::archive_policy::validate_tree(staging.path())?;
    let mut found = None;
    for entry in WalkDir::new(staging.path())
        .max_depth(4)
        .into_iter()
        .flatten()
    {
        if entry.file_type().is_file()
            && entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case("libxess_fg.dll")
        {
            found = Some(entry.path().to_path_buf());
            break;
        }
    }
    let source = found.ok_or("В архиве libxess_fg.zip не найден файл libxess_fg.dll")?;
    if fs::metadata(&source).map_err(|e| e.to_string())?.len() > 128 * 1024 * 1024 {
        return Err("Файл libxess_fg.dll слишком большой".into());
    }
    fs::create_dir_all(&cache_dir)
        .map_err(|e| format!("Не удалось создать папку кэша libxess_fg: {e}"))?;
    crate::durable::copy_fast(&source, &cached_dll)?;
    let _ = fs::remove_file(&zip_path);
    let _ = fs::remove_file(crate::download::sha256_sidecar_path(&zip_path));
    Ok(cached_dll)
}

fn ensure_local_optipatcher_file(base_dir: &Path) -> Result<PathBuf, String> {
    let plugins_cache = base_dir.join("optiscaler").join("plugins");
    fs::create_dir_all(&plugins_cache)
        .map_err(|e| format!("Не удалось создать папку кэша плагинов OptiScaler: {e}"))?;
    let target = plugins_cache.join(OPTIPATCHER_ASI_NAME);
    let expected = format!("{:x}", Sha256::digest(EMBEDDED_OPTIPATCHER_ASI));
    if crate::durable::hash_file(&target).ok().as_deref() != Some(expected.as_str()) {
        crate::durable::write(&target, EMBEDDED_OPTIPATCHER_ASI).map_err(|e| {
            format!("Не удалось распаковать встроенный {OPTIPATCHER_ASI_NAME}: {e}")
        })?;
        if crate::durable::hash_file(&target)? != expected {
            return Err(format!(
                "Проверка SHA-256 встроенного {OPTIPATCHER_ASI_NAME} не пройдена"
            ));
        }
    }
    Ok(target)
}

fn is_safe_relative_path(path: &Path) -> bool {
    !path.is_absolute()
        && path
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

fn sevenz_extract_impl(path: &Path, dest: &Path) -> Result<(), String> {
    use sevenz_rust2::{ArchiveReader, Error as SevenZError, Password};
    let mut reader = ArchiveReader::open(path, Password::empty())
        .map_err(|e| format!("Повреждён 7Z или требуется пароль: {e}"))?;
    let archive_size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let mut policy = crate::archive_policy::SevenZPolicy::new(dest, archive_size);
    for entry in &reader.archive().files {
        policy.check_entry(
            &entry.name,
            entry.size,
            entry.compressed_size,
            entry.is_directory,
            entry.is_anti_item,
            entry.windows_attributes,
        )?;
    }
    let mut failure: Option<String> = None;
    let result = reader.for_each_entries(|entry, data| {
        match policy.write_entry(&entry.name, entry.size, entry.is_directory, data) {
            Ok(()) => Ok(true),
            Err(error) => {
                failure = Some(error.clone());
                Err(SevenZError::Other(error.into()))
            }
        }
    });
    if let Some(error) = failure {
        return Err(error);
    }
    result.map_err(|e| format!("Не удалось распаковать 7z-архив: {e}"))?;
    policy.finish()
}

pub(crate) fn register_archive_decoders() {
    crate::archive_policy::register_sevenz_decoder(sevenz_extract_impl);
}

fn extract_archive(archive_path: &Path, dest: &Path) -> Result<(), String> {
    register_archive_decoders();
    crate::archive_policy::extract(archive_path, dest, None)
}

fn find_optiscaler_root(staging: &Path) -> Result<(PathBuf, PathBuf), String> {
    let mut legacy_nvngx: Option<(PathBuf, PathBuf)> = None;
    for entry in WalkDir::new(staging).max_depth(5).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy();
        if name.eq_ignore_ascii_case("OptiScaler.dll") {
            let root = entry.path().parent().unwrap_or(staging).to_path_buf();
            return Ok((root, entry.path().to_path_buf()));
        }
        if name.eq_ignore_ascii_case("nvngx.dll") && legacy_nvngx.is_none() {
            let root = entry.path().parent().unwrap_or(staging).to_path_buf();
            legacy_nvngx = Some((root, entry.path().to_path_buf()));
        }
    }
    legacy_nvngx.ok_or_else(|| {
        "В архиве не найден файл OptiScaler.dll (или nvngx.dll). Проверьте, что это релиз OptiScaler.".into()
    })
}

// Старые архивы могут содержать отдельный плагин вместе со встроенной функцией.
fn is_legacy_babaneural(path: &Path) -> bool {
    path.file_name().is_some_and(|name| {
        name.eq_ignore_ascii_case("BabaNeural.asi") || name.eq_ignore_ascii_case("BabaNeural.log")
    })
}

fn should_skip_package_file(rel: &Path) -> bool {
    let lower = rel.to_string_lossy().to_ascii_lowercase();
    if is_legacy_babaneural(rel)
        || lower.ends_with(".bat")
        || lower.ends_with(".cmd")
        || lower.ends_with(".ps1")
        || lower.ends_with(".sh")
        || lower.ends_with(".md")
        || lower.ends_with(".txt") && !lower.contains("license")
    {
        return true;
    }
    false
}

struct DirTransaction {
    root: PathBuf,
    stage: Option<tempfile::TempDir>,
    moved: Vec<(String, PathBuf, PathBuf)>,
    moved_keys: HashSet<String>,
    created: Vec<(String, PathBuf)>,
    created_keys: HashSet<String>,
    created_dirs: Vec<PathBuf>,
    cleanup_dirs: Vec<PathBuf>,
    committed: bool,
    rolled_back: bool,
}

impl DirTransaction {
    fn key(rel: &Path) -> String {
        rel.to_string_lossy()
            .replace('\\', "/")
            .to_ascii_lowercase()
    }

    fn begin(root: &Path) -> Result<Self, String> {
        if !root.is_dir() {
            return Err("Папка установки не найдена".into());
        }
        let stage = tempfile::Builder::new()
            .prefix(".cgs-optiscaler-stage-")
            .tempdir_in(root)
            .map_err(|e| format!("Не удалось создать папку этапа установки: {e}"))?;
        Ok(Self {
            root: root.to_path_buf(),
            stage: Some(stage),
            moved: Vec::new(),
            moved_keys: HashSet::new(),
            created: Vec::new(),
            created_keys: HashSet::new(),
            created_dirs: Vec::new(),
            cleanup_dirs: Vec::new(),
            committed: false,
            rolled_back: false,
        })
    }

    fn ensure_parent(&mut self, rel: &Path) -> Result<(), String> {
        let Some(parent) = rel.parent() else {
            return Ok(());
        };
        let mut current = PathBuf::new();
        for component in parent.components() {
            current.push(component);
            let path = self.root.join(&current);
            match fs::symlink_metadata(&path) {
                Ok(meta) => {
                    if crate::safe_path::is_link(&meta) || !meta.is_dir() {
                        return Err(format!("Недопустимый путь {}", current.display()));
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    fs::create_dir(&path)
                        .map_err(|e| format!("Не удалось создать папку {}: {e}", path.display()))?;
                    self.created_dirs.push(current.clone());
                }
                Err(e) => {
                    return Err(format!("Не удалось проверить {}: {e}", path.display()));
                }
            }
        }
        Ok(())
    }

    fn move_aside(&mut self, rel: &Path) -> Result<(), String> {
        let key = Self::key(rel);
        if self.moved_keys.contains(&key) {
            return Ok(());
        }
        let src = self.root.join(rel);
        let meta = match fs::symlink_metadata(&src) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(format!("Не удалось проверить {}: {e}", rel.display())),
        };
        if crate::safe_path::is_link(&meta) || !meta.is_file() {
            return Err(format!("Недопустимый файл {}", rel.display()));
        }
        let saved = self
            .stage
            .as_ref()
            .ok_or("Этап установки уже закрыт")?
            .path()
            .join("old")
            .join(rel);
        if let Some(parent) = saved.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::rename(&src, &saved)
            .map_err(|e| format!("Не удалось сохранить {} для отката: {e}", rel.display()))?;
        self.moved.push((key.clone(), rel.to_path_buf(), saved));
        self.moved_keys.insert(key);
        Ok(())
    }

    fn write_bytes(&mut self, rel: &Path, bytes: &[u8]) -> Result<(), String> {
        self.ensure_parent(rel)?;
        let key = Self::key(rel);
        if !self.moved_keys.contains(&key) && self.root.join(rel).exists() {
            self.move_aside(rel)?;
        }
        crate::durable::write(&self.root.join(rel), bytes)?;
        if self.created_keys.insert(key.clone()) {
            self.created.push((key, rel.to_path_buf()));
        }
        Ok(())
    }

    fn copy_from(&mut self, rel: &Path, src: &Path) -> Result<(), String> {
        self.ensure_parent(rel)?;
        let key = Self::key(rel);
        if !self.moved_keys.contains(&key) && self.root.join(rel).exists() {
            self.move_aside(rel)?;
        }
        crate::durable::copy_fast(src, &self.root.join(rel))?;
        if self.created_keys.insert(key.clone()) {
            self.created.push((key, rel.to_path_buf()));
        }
        Ok(())
    }

    fn move_from(&mut self, rel: &Path, src: &Path) -> Result<(), String> {
        self.ensure_parent(rel)?;
        let key = Self::key(rel);
        let target = self.root.join(rel);
        if !self.moved_keys.contains(&key) && target.exists() {
            self.move_aside(rel)?;
        }
        if target.exists() {
            fs::remove_file(&target)
                .map_err(|e| format!("Не удалось заменить {}: {e}", rel.display()))?;
        }
        if fs::rename(src, &target).is_err() {
            crate::durable::copy_fast(src, &target)?;
            let _ = fs::remove_file(src);
        }
        if self.created_keys.insert(key.clone()) {
            self.created.push((key, rel.to_path_buf()));
        }
        Ok(())
    }

    fn remove_file(&mut self, rel: &Path) -> Result<(), String> {
        let key = Self::key(rel);
        if self.created_keys.contains(&key) {
            let path = self.root.join(rel);
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("Не удалось удалить {}: {e}", rel.display())),
            }
            self.created_keys.remove(&key);
            self.created.retain(|(k, _)| k != &key);
            // Если файл ранее перенесли в резерв (moved_keys), резервная копия остаётся для отката
            return Ok(());
        }
        self.move_aside(rel)
    }

    fn remove_tree_files(&mut self, rel_dir: &Path) -> Result<(), String> {
        let dir = self.root.join(rel_dir);
        if !dir.exists() {
            return Ok(());
        }
        let meta = fs::symlink_metadata(&dir).map_err(|e| e.to_string())?;
        if crate::safe_path::is_link(&meta) || !meta.is_dir() {
            return Err(format!("Недопустимая папка {}", rel_dir.display()));
        }
        let mut files = Vec::new();
        let mut subdirs = Vec::new();
        for entry in WalkDir::new(&dir).follow_links(false) {
            let entry = entry.map_err(|e| e.to_string())?;
            if entry.path() == dir {
                continue;
            }
            let meta = fs::symlink_metadata(entry.path()).map_err(|e| e.to_string())?;
            if crate::safe_path::is_link(&meta) {
                return Err("Ссылка в удаляемой папке запрещена".into());
            }
            let rel = entry
                .path()
                .strip_prefix(&self.root)
                .map_err(|e| e.to_string())?
                .to_path_buf();
            if meta.is_file() {
                files.push(rel);
            } else if meta.is_dir() {
                subdirs.push(rel);
            }
        }
        for rel in files {
            self.move_aside(&rel)?;
        }
        self.cleanup_dirs.extend(subdirs);
        self.cleanup_dirs.push(rel_dir.to_path_buf());
        Ok(())
    }

    fn schedule_cleanup_dir(&mut self, rel: &Path) {
        self.cleanup_dirs.push(rel.to_path_buf());
    }

    fn commit(mut self) -> Result<(), String> {
        self.committed = true;
        let mut dirs = std::mem::take(&mut self.cleanup_dirs);
        dirs.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
        for rel in dirs {
            let _ = fs::remove_dir(self.root.join(rel));
        }
        self.stage.take();
        Ok(())
    }

    fn rollback(&mut self) -> Result<(), String> {
        if self.committed || self.rolled_back {
            return Ok(());
        }
        self.rolled_back = true;
        let mut errors = Vec::new();
        for (_, rel) in self.created.iter().rev() {
            let path = self.root.join(rel);
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => errors.push(format!("{}: {e}", rel.display())),
            }
        }
        for (_, rel, saved) in self.moved.iter().rev() {
            let target = self.root.join(rel);
            if let Some(parent) = target.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if target.exists() {
                if let Err(e) = fs::remove_file(&target) {
                    errors.push(format!("{}: {e}", rel.display()));
                    continue;
                }
            }
            if let Err(e) = fs::rename(saved, &target) {
                errors.push(format!("{}: {e}", rel.display()));
            }
        }
        for dir in self.created_dirs.iter().rev() {
            let _ = fs::remove_dir(self.root.join(dir));
        }
        if errors.is_empty() {
            Ok(())
        } else {
            if let Some(stage) = self.stage.take() {
                let kept = stage.keep();
                errors.push(format!("Сохранённые копии: {}", kept.display()));
            }
            Err(errors.join("; "))
        }
    }
}

impl Drop for DirTransaction {
    fn drop(&mut self) {
        if !self.committed && !self.rolled_back {
            let _ = self.rollback();
        }
    }
}

fn uninstall_in_dir_tx(
    install_dir: &Path,
    tx: &mut DirTransaction,
    logs: &mut Vec<String>,
    preserve_fg: bool,
) -> Result<Option<Vec<String>>, String> {
    let Some(manifest) = read_manifest(install_dir) else {
        return Ok(None);
    };

    smart_menu::ensure_active(install_dir, &manifest)?;
    if install_dir.join(".cgs-rr-lock").exists() {
        return Err("Дождитесь завершения операции Ray Reconstruction".into());
    }
    if !preserve_fg {
        ray_reconstruction::remove_managed(install_dir)?;
    }

    let backup_root = install_dir.join(BACKUP_DIR);
    let mut restored = HashSet::new();
    for rel_str in &manifest.backed_up_files {
        let rel = Path::new(rel_str);
        if !is_safe_relative_path(rel) {
            continue;
        }
        let backup = backup_root.join(rel);
        if !backup.is_file() {
            continue;
        }
        tx.copy_from(rel, &backup)?;
        let backup_rel = Path::new(BACKUP_DIR).join(rel);
        tx.remove_file(&backup_rel)?;
        restored.insert(
            rel.to_string_lossy()
                .replace('\\', "/")
                .to_ascii_lowercase(),
        );
        logs.push(format!("Восстановлен оригинал {rel_str}"));
    }

    let mut preserved_fg_files = Vec::new();
    for rel_str in &manifest.installed_files {
        let rel = Path::new(rel_str);
        if !is_safe_relative_path(rel) {
            continue;
        }
        if preserve_fg && is_fg_module_rel_path(rel_str) {
            if install_dir.join(rel).is_file() {
                preserved_fg_files.push(rel_str.clone());
            }
            continue;
        }
        let key = rel
            .to_string_lossy()
            .replace('\\', "/")
            .to_ascii_lowercase();
        if restored.contains(&key) {
            continue;
        }
        let target = install_dir.join(rel);
        if target.is_file() {
            tx.remove_file(rel)?;
            logs.push(format!("Удалён файл {rel_str}"));
        }
    }

    if manifest.channel == scene::CHANNEL {
        tx.schedule_cleanup_dir(Path::new("optiscaler/custom"));
    }
    for rel_str in &manifest.installed_files {
        if preserve_fg && is_fg_module_rel_path(rel_str) {
            continue;
        }
        let mut cur = Path::new(rel_str).parent();
        while let Some(parent) = cur {
            if parent.as_os_str().is_empty() {
                break;
            }
            tx.schedule_cleanup_dir(parent);
            cur = parent.parent();
        }
    }
    if manifest.channel != scene::CHANNEL && backup_root.is_dir() {
        tx.remove_tree_files(Path::new(BACKUP_DIR))?;
    }
    tx.remove_file(Path::new(MANIFEST_FILE))?;
    if !preserve_fg && manifest.channel != scene::CHANNEL {
        tx.remove_file(Path::new("OptiScaler.log"))?;
    }

    Ok(Some(preserved_fg_files))
}

fn uninstall_in_dir(
    install_dir: &Path,
    logs: &mut Vec<String>,
    preserve_fg: bool,
) -> Result<Option<Vec<String>>, String> {
    if read_manifest(install_dir).is_none() {
        return Ok(None);
    }
    let mut tx = DirTransaction::begin(install_dir)?;
    match uninstall_in_dir_tx(install_dir, &mut tx, logs, preserve_fg) {
        Ok(result) => {
            tx.commit()?;
            Ok(result)
        }
        Err(error) => {
            let rollback = tx.rollback();
            Err(match rollback {
                Ok(()) => error,
                Err(rollback_error) => {
                    format!("{error}. Откат выполнен не полностью: {rollback_error}")
                }
            })
        }
    }
}

pub(crate) fn install_optiscaler_impl(
    base_dir: &Path,
    request: &OptiInstallRequest,
    app: Option<&AppHandle>,
) -> Result<OptiActionResult, String> {
    let _token = begin_install();
    let exe = Path::new(request.exe_path.trim());
    crate::safe_path::validate_absolute(exe)?;
    let resources = if exe.is_file() {
        match exe.parent() {
            Some(dir) => vec![dir.to_path_buf(), base_dir.to_path_buf()],
            None => vec![base_dir.to_path_buf()],
        }
    } else {
        vec![base_dir.to_path_buf()]
    };
    crate::jobs::run(&resources, "Установка OptiScaler", || {
        if exe.is_file() {
            let dir = exe
                .parent()
                .ok_or("Не удалось определить папку установки")?;
            if let Some(old) = read_manifest(dir) {
                if old
                    .proxy_dll
                    .eq_ignore_ascii_case(validate_proxy_name(&request.proxy_dll)?)
                    && request.local_archive_path.is_none()
                {
                    if unity::directory(dir)
                        && !unity::game(exe)
                        && fs::read_dir(dir)
                            .map_err(cache::err)?
                            .flatten()
                            .any(|e| unity::game(&e.path()))
                    {
                        return Err("Для Unity выберите основной EXE игры".into());
                    }
                    return profiles::upgrade(base_dir, dir, &old, request, app);
                }
            }
        }
        install_package(base_dir, request, app, None)
    })?
}

struct BuiltPackage {
    manifest: OptiManifest,
}

#[allow(clippy::too_many_arguments)]
fn build_package_into(
    base_dir: &Path,
    request: &OptiInstallRequest,
    app: Option<&AppHandle>,
    target_dir: &Path,
    profile: Profile,
    existing_ini: Option<String>,
    previous_bridge: Option<Vec<u8>>,
    scene_layout: bool,
    unity_game: bool,
    proxy_dll: &str,
    logs: &mut Vec<String>,
) -> Result<BuiltPackage, String> {
    let archive_path = if let Some(local) = &request.local_archive_path {
        let path = PathBuf::from(local.trim());
        crate::safe_path::validate_absolute(&path)?;
        if !path.is_file() {
            return Err("Указанный локальный архив не найден".into());
        }
        let size = fs::metadata(&path)
            .map_err(|e| format!("Не удалось проверить локальный архив: {e}"))?
            .len();
        if size == 0 || size > MAX_ARCHIVE_BYTES {
            return Err("Локальный архив пуст или превышает 160 МБ".into());
        }
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(ext.as_str(), "zip" | "7z") {
            return Err("Поддерживаются только архивы .7z и .zip".into());
        }
        logs.push(format!(
            "Используется локальный архив: {}",
            display_path(&path)
        ));
        path
    } else {
        let asset_name = request
            .asset_name
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .ok_or("Не указано имя архива релиза")?;
        let url = request
            .download_url
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .ok_or("Не указана ссылка загрузки релиза")?;
        if !is_allowed_download_url(url) {
            return Err("Недопустимый URL загрузки OptiScaler".into());
        }
        let expected_repo = if normalize_channel(&request.channel) == "nightly" {
            "optiscaler/OptiScaler-nightly"
        } else {
            "optiscaler/OptiScaler"
        };
        if let Some((repo, _, _)) = parse_release_url(url) {
            if repo != expected_repo {
                return Err("Ссылка релиза не соответствует выбранному каналу OptiScaler".into());
            }
        }
        let cached = archive_cache_path(base_dir, &request.channel, asset_name);
        let meta = resolve_asset_meta_cached(
            url,
            asset_name,
            request.digest.as_deref(),
            &cached,
            base_dir,
        )?;
        if cached.is_file() && cached_archive_matches(&cached, &meta.digest)? {
            logs.push(format!("Найден кэшированный архив: {asset_name}"));
            emit_progress(
                app,
                "extract",
                format!("Используем кэш: {asset_name}"),
                100,
                100,
                0.0,
            );
            let _ = crate::download::write_sha256_sidecar(&cached, &meta.digest);
        } else {
            logs.push(format!("Загрузка {asset_name}…"));
            ensure_archive_cached(url, &cached, app, asset_name, &meta)?;
            logs.push(format!("Архив сохранён в кэш: {asset_name}"));
        }
        cached
    };

    check_cancelled()?;
    emit_progress(app, "extract", "Распаковка архива OptiScaler…", 0, 0, 0.0);

    let staging = cache::unpack(
        Some(base_dir),
        &archive_path,
        if request.channel == "nightly" {
            "nightly"
        } else {
            "other"
        },
    )?;
    check_cancelled()?;

    let (pkg_root, core_dll) = find_optiscaler_root(staging.path())?;
    let bundle = unity::Bundle::prepare(
        unity_game,
        app,
        request.unity_bridge_version.as_deref(),
        request.unity_mfg_version.as_deref(),
        request.unity_xefg_version.as_deref(),
    )?;
    let local_streamline = ensure_local_streamline_dir(base_dir, app)?;
    let local_libxess_fg = ensure_local_libxess_fg_file(base_dir, app)?;
    check_cancelled()?;
    logs.push(format!(
        "Найден основной модуль: {}",
        core_dll.file_name().unwrap_or_default().to_string_lossy()
    ));

    emit_progress(
        app,
        "install",
        format!("Копирование файлов ({proxy_dll})…"),
        0,
        0,
        0.0,
    );

    fs::create_dir_all(target_dir).map_err(|e| e.to_string())?;
    let mut installed_files: Vec<String> = Vec::new();

    let proxy_rel = PathBuf::from(proxy_dll);
    crate::durable::copy_fast(&core_dll, &target_dir.join(&proxy_rel))?;
    installed_files.push(proxy_dll.to_string());
    logs.push(format!("Установлен proxy DLL: {proxy_dll}"));

    let mut bundled_ini: Option<String> = None;
    for entry in WalkDir::new(&pkg_root).max_depth(4).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let src = entry.path();
        if src == core_dll {
            continue;
        }
        let Ok(rel) = src.strip_prefix(&pkg_root) else {
            continue;
        };
        if !is_safe_relative_path(rel) || should_skip_package_file(rel) {
            continue;
        }
        if rel.components().count() == 1
            && rel
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case(INI_FILE))
        {
            bundled_ini = fs::read_to_string(src).ok();
            continue;
        }
        let lower = rel
            .to_string_lossy()
            .replace('\\', "/")
            .to_ascii_lowercase();
        if profile.skip(&lower)
            || lower.ends_with("unityupscalerbridge.asi")
            || lower.ends_with("unityupscalerbridge.ini")
        {
            continue;
        }
        if rel.components().count() == 1
            && rel
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("OptiScaler.dll"))
        {
            continue;
        }
        let rel_norm = rel.to_string_lossy().replace('\\', "/");
        if rel_norm.eq_ignore_ascii_case(proxy_dll) {
            continue;
        }
        let target = target_dir.join(rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Не удалось создать папку {}: {e}", parent.display()))?;
        }
        crate::durable::copy_fast(src, &target)?;
        if !installed_files
            .iter()
            .any(|f| f.eq_ignore_ascii_case(&rel_norm))
        {
            installed_files.push(rel_norm);
        }
    }

    if scene_layout {
        fs::create_dir_all(target_dir.join("optiscaler/plugins")).map_err(|e| e.to_string())?;
        if bundled_ini.as_ref().is_none_or(|ini| ini.trim().is_empty()) {
            return Err("В архиве Nightly отсутствует корректный OptiScaler.ini".into());
        }
    } else if !unity_game {
        let local_optipatcher = ensure_local_optipatcher_file(base_dir)?;
        let patcher_rel = Path::new("optiscaler")
            .join("plugins")
            .join(OPTIPATCHER_ASI_NAME);
        let patcher_rel_norm = patcher_rel.to_string_lossy().replace('\\', "/");
        let patcher_target = target_dir.join(&patcher_rel);
        if let Some(parent) = patcher_target.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Не удалось создать папку {}: {e}", parent.display()))?;
        }
        crate::durable::copy_fast(&local_optipatcher, &patcher_target)?;
        if !installed_files
            .iter()
            .any(|f| f.eq_ignore_ascii_case(&patcher_rel_norm))
        {
            installed_files.push(patcher_rel_norm);
        }
        logs.push(format!(
            "Установлен встроенный плагин optiscaler\\plugins\\{OPTIPATCHER_ASI_NAME}"
        ));
    }

    let ini_rel = PathBuf::from(INI_FILE);
    let base_ini = if unity_game {
        existing_ini.or(bundled_ini)
    } else {
        bundled_ini.or(existing_ini)
    }
    .unwrap_or_else(|| DEFAULT_OPTISCALER_INI.to_string());
    let mut effective_config = request.config.clone();
    profile.configure(&mut effective_config);
    let patched_ini = patch_optiscaler_ini(&base_ini, &effective_config);
    crate::durable::write(&target_dir.join(&ini_rel), patched_ini.as_bytes())?;
    if !installed_files
        .iter()
        .any(|f| f.eq_ignore_ascii_case(INI_FILE))
    {
        installed_files.push(INI_FILE.to_string());
    }
    logs.push(format!("Настроен и записан {INI_FILE}"));

    if local_streamline.is_dir() {
        emit_progress(
            app,
            "install",
            "Копирование папки optiscaler\\streamline…",
            0,
            0,
            0.0,
        );
        let mut copied_streamline = 0usize;
        for entry in WalkDir::new(&local_streamline)
            .max_depth(3)
            .into_iter()
            .flatten()
        {
            check_cancelled()?;
            if !entry.file_type().is_file() {
                continue;
            }
            let src = entry.path();
            let Ok(sub_rel) = src.strip_prefix(&local_streamline) else {
                continue;
            };
            let rel = Path::new("optiscaler").join("streamline").join(sub_rel);
            if !is_safe_relative_path(&rel) || is_legacy_babaneural(&rel) {
                continue;
            }
            let rel_norm = rel.to_string_lossy().replace('\\', "/");
            if installed_files
                .iter()
                .any(|f| f.eq_ignore_ascii_case(&rel_norm))
            {
                continue;
            }
            let target = target_dir.join(&rel);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Не удалось создать папку {}: {e}", parent.display()))?;
            }
            crate::durable::copy_fast(src, &target)?;
            installed_files.push(rel_norm);
            copied_streamline += 1;
        }
        if copied_streamline > 0 {
            logs.push(format!(
                "Установлена папка optiscaler\\streamline ({copied_streamline} файлов)"
            ));
        }
    }

    if local_libxess_fg.is_file() {
        emit_progress(
            app,
            "install",
            "Установка libxess_fg.dll в optiscaler\\…",
            0,
            0,
            0.0,
        );
        let rel = Path::new("optiscaler").join("libxess_fg.dll");
        let rel_norm = "optiscaler/libxess_fg.dll".to_string();
        let target = target_dir.join(&rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Не удалось создать папку {}: {e}", parent.display()))?;
        }
        crate::durable::copy_fast(&local_libxess_fg, &target)?;
        if !installed_files
            .iter()
            .any(|f| f.eq_ignore_ascii_case(&rel_norm))
        {
            installed_files.push(rel_norm);
        }
        logs.push("Установлен/обновлён файл optiscaler\\libxess_fg.dll".into());
    }

    for (rel, src) in &bundle.files {
        let target = target_dir.join(rel);
        let parent = target
            .parent()
            .ok_or_else(|| format!("Недопустимый путь {rel}"))?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        if let Some(bytes) = previous_bridge
            .as_ref()
            .filter(|_| rel == "optiscaler/plugins/UnityUpscalerBridge.ini")
        {
            crate::durable::write(&target, bytes)?;
        } else {
            crate::durable::copy_fast(src, &target)?;
        }
        if !installed_files.iter().any(|v| v.eq_ignore_ascii_case(rel)) {
            installed_files.push(rel.clone());
        }
    }
    logs.extend(bundle.versions);

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let manifest = OptiManifest {
        version: request.version.clone(),
        channel: request.channel.clone(),
        proxy_dll: proxy_dll.to_string(),
        installed_files,
        backed_up_files: Vec::new(),
        bridge_version: bundle.bridge_version,
        installed_at: now,
    };
    Ok(BuiltPackage { manifest })
}

fn install_package(
    base_dir: &Path,
    request: &OptiInstallRequest,
    app: Option<&AppHandle>,
    stage: Option<(&Path, Profile)>,
) -> Result<OptiActionResult, String> {
    let scene_layout = stage.is_some_and(|(_, p)| p == Profile::SceneFeed);
    let proxy_dll = validate_proxy_name(&request.proxy_dll)?;
    let exe_path = PathBuf::from(request.exe_path.trim());
    let install_dir = if let Some((stage_dir, _)) = stage {
        stage_dir.to_path_buf()
    } else {
        crate::safe_path::validate_absolute(&exe_path)?;
        if !exe_path.is_file() {
            return Err("Выбранный исполняемый файл игры не найден".into());
        }
        exe_path
            .parent()
            .ok_or("Не удалось определить папку установки")?
            .to_path_buf()
    };

    let mut logs = Vec::new();
    scene::protect(&install_dir)?;
    let profile = stage
        .map(|(_, p)| p)
        .unwrap_or_else(|| Profile::select(unity::directory(&install_dir), false));
    let unity_game = profile == Profile::Unity;
    if stage.is_none()
        && unity_game
        && !unity::game(&exe_path)
        && fs::read_dir(&install_dir)
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| {
                let path = e.path();
                path.extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("exe"))
                    && unity::game(&path)
            })
    {
        return Err(
            "Для Unity выберите EXE, рядом с которым находится одноимённая папка _Data.".into(),
        );
    }

    let existing_ini = fs::read_to_string(install_dir.join(INI_FILE)).ok();
    let bridge_ini = install_dir.join("optiscaler/plugins/UnityUpscalerBridge.ini");
    let previous_bridge = if unity_game && bridge_ini.is_file() {
        Some(fs::read(&bridge_ini).map_err(|e| e.to_string())?)
    } else {
        None
    };

    if let Some((stage_dir, _)) = stage {
        fs::create_dir_all(stage_dir).map_err(|e| e.to_string())?;
        let built = build_package_into(
            base_dir,
            request,
            app,
            stage_dir,
            profile,
            existing_ini,
            previous_bridge,
            scene_layout,
            unity_game,
            proxy_dll,
            &mut logs,
        )?;
        write_manifest(stage_dir, &built.manifest)?;
        return Ok(OptiActionResult {
            success: true,
            message: format!(
                "OptiScaler {} установлен как {}",
                request.version, proxy_dll
            ),
            logs,
        });
    }

    let stage_tmp = tempfile::Builder::new()
        .prefix(".cgs-optiscaler-stage-")
        .tempdir_in(&install_dir)
        .map_err(|e| format!("Не удалось создать папку этапа установки: {e}"))?;
    let built = build_package_into(
        base_dir,
        request,
        app,
        stage_tmp.path(),
        profile,
        existing_ini,
        previous_bridge,
        scene_layout,
        unity_game,
        proxy_dll,
        &mut logs,
    )?;

    let mut tx = DirTransaction::begin(&install_dir)?;
    let publish = (|| -> Result<(), String> {
        let old_manifest = read_manifest(&install_dir);
        let preserved_fg_files = if old_manifest.is_some() {
            logs.push("Удаление предыдущей установленной версии OptiScaler…".into());
            uninstall_in_dir_tx(&install_dir, &mut tx, &mut logs, true)?.unwrap_or_default()
        } else {
            Vec::new()
        };
        let mut installed_files: Vec<String> = preserved_fg_files;
        let mut backed_up_files: Vec<String> = Vec::new();

        let plugins = install_dir.join("optiscaler/plugins");
        if plugins.is_dir() {
            for entry in
                fs::read_dir(&plugins).map_err(|e| format!("{}: {e}", plugins.display()))?
            {
                let entry = entry.map_err(|e| e.to_string())?;
                if !is_legacy_babaneural(&entry.path())
                    || !entry.file_type().map_err(|e| e.to_string())?.is_file()
                {
                    continue;
                }
                let rel = Path::new("optiscaler/plugins").join(entry.file_name());
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                if !backed_up_files
                    .iter()
                    .any(|f| f.eq_ignore_ascii_case(&rel_str))
                {
                    let backup_rel = Path::new(BACKUP_DIR).join(&rel);
                    tx.copy_from(&backup_rel, &entry.path())?;
                    backed_up_files.push(rel_str.clone());
                    logs.push(format!("Создан бэкап существующего файла: {rel_str}"));
                }
                tx.remove_file(&rel)?;
                logs.push(format!("Отключён устаревший плагин {rel_str}"));
            }
        }

        let mut staged_files = Vec::new();
        for entry in WalkDir::new(stage_tmp.path()).follow_links(false) {
            let entry = entry.map_err(|e| e.to_string())?;
            if !entry.file_type().is_file() {
                continue;
            }
            let rel = entry
                .path()
                .strip_prefix(stage_tmp.path())
                .map_err(|e| e.to_string())?
                .to_path_buf();
            if rel == Path::new(MANIFEST_FILE) {
                continue;
            }
            if !is_safe_relative_path(&rel) {
                return Err(format!("Недопустимый путь в пакете: {}", rel.display()));
            }
            staged_files.push((rel, entry.path().to_path_buf()));
        }

        for (rel, src) in &staged_files {
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            let target = install_dir.join(rel);
            if target.is_file() {
                let backup_rel = Path::new(BACKUP_DIR).join(rel);
                tx.copy_from(&backup_rel, &target)?;
                if !backed_up_files
                    .iter()
                    .any(|f| f.eq_ignore_ascii_case(&rel_str))
                {
                    backed_up_files.push(rel_str.clone());
                    logs.push(format!("Создан бэкап существующего файла: {rel_str}"));
                }
            }
            tx.move_from(rel, src)?;
            if !installed_files
                .iter()
                .any(|f| f.eq_ignore_ascii_case(&rel_str))
            {
                installed_files.push(rel_str);
            }
        }

        let manifest = OptiManifest {
            version: request.version.clone(),
            channel: request.channel.clone(),
            proxy_dll: proxy_dll.to_string(),
            installed_files,
            backed_up_files,
            bridge_version: built.manifest.bridge_version.clone(),
            installed_at: built.manifest.installed_at,
        };
        let json = serde_json::to_vec_pretty(&manifest)
            .map_err(|e| format!("Ошибка сериализации манифеста: {e}"))?;
        tx.write_bytes(Path::new(MANIFEST_FILE), &json)?;
        Ok(())
    })();

    match publish {
        Ok(()) => {
            tx.commit()?;
            drop(stage_tmp);
            Ok(OptiActionResult {
                success: true,
                message: format!(
                    "OptiScaler {} установлен как {}",
                    request.version, proxy_dll
                ),
                logs,
            })
        }
        Err(error) => {
            let rollback = tx.rollback();
            drop(stage_tmp);
            Err(match rollback {
                Ok(()) => error,
                Err(rollback_error) => {
                    format!("{error}. Откат выполнен не полностью: {rollback_error}")
                }
            })
        }
    }
}

fn save_config_impl(request: &OptiSaveConfigRequest) -> Result<OptiActionResult, String> {
    let exe_path = PathBuf::from(request.exe_path.trim());
    crate::safe_path::validate_absolute(&exe_path)?;
    let install_dir = if exe_path.is_file() {
        exe_path
            .parent()
            .ok_or("Не удалось определить папку установки")?
            .to_path_buf()
    } else if exe_path.is_dir() {
        exe_path
    } else {
        return Err("Указанный путь игры не найден".into());
    };
    crate::jobs::run(
        std::slice::from_ref(&install_dir),
        "Сохранение настроек OptiScaler",
        || -> Result<OptiActionResult, String> {
            let ini_path = install_dir.join(INI_FILE);
            let next_content = if let Some(raw) = &request.raw_ini {
                if raw.len() > 1024 * 1024 {
                    return Err("Содержимое OptiScaler.ini превышает 1 МБ".into());
                }
                raw.clone()
            } else if let Some(config) = &request.config {
                let base = fs::read_to_string(&ini_path)
                    .unwrap_or_else(|_| DEFAULT_OPTISCALER_INI.to_string());
                patch_optiscaler_ini(&base, config)
            } else {
                return Err("Не переданы настройки для сохранения".into());
            };
            crate::durable::write(&ini_path, next_content.as_bytes())
                .map_err(|e| format!("Не удалось сохранить {INI_FILE}: {e}"))?;
            Ok(OptiActionResult {
                success: true,
                message: format!("Настройки {INI_FILE} сохранены"),
                logs: vec![format!("Обновлён файл {}", display_path(&ini_path))],
            })
        },
    )?
}

pub(crate) fn uninstall_optiscaler_impl(exe_path: &str) -> Result<OptiActionResult, String> {
    let path = PathBuf::from(exe_path.trim());
    crate::safe_path::validate_absolute(&path)?;
    let install_dir = if path.is_file() {
        path.parent()
            .ok_or("Не удалось определить папку установки")?
            .to_path_buf()
    } else if path.is_dir() {
        path
    } else {
        return Err("Указанный путь игры не найден".into());
    };

    crate::jobs::run(
        std::slice::from_ref(&install_dir),
        "Удаление OptiScaler",
        || -> Result<OptiActionResult, String> {
            let mut logs = Vec::new();
            if uninstall_in_dir(&install_dir, &mut logs, false)?.is_some() {
                return Ok(OptiActionResult {
                    success: true,
                    message: "OptiScaler удалён, оригинальные файлы восстановлены".into(),
                    logs,
                });
            }

            let ini_path = install_dir.join(INI_FILE);
            let log_path = install_dir.join("OptiScaler.log");
            let raw_dll = install_dir.join("OptiScaler.dll");
            let detected_proxy = detect_proxy_dll_in_dir(&install_dir, None)
                .filter(|p| is_optiscaler_dll(&install_dir.join(p)));
            let mut candidates = vec![ini_path, log_path, raw_dll];
            if let Some(proxy_name) = detected_proxy {
                candidates.push(install_dir.join(proxy_name));
            }
            let mut tx = DirTransaction::begin(&install_dir)?;
            let result = (|| -> Result<bool, String> {
                let mut removed_any = false;
                for candidate in candidates {
                    if candidate.is_file() {
                        let rel = candidate
                            .strip_prefix(&install_dir)
                            .map_err(|e| e.to_string())?
                            .to_path_buf();
                        tx.remove_file(&rel)?;
                        logs.push(format!(
                            "Удалён файл {}",
                            candidate.file_name().unwrap_or_default().to_string_lossy()
                        ));
                        removed_any = true;
                    }
                }
                Ok(removed_any)
            })();
            match result {
                Ok(true) => {
                    tx.commit()?;
                    Ok(OptiActionResult {
                        success: true,
                        message: "Файлы ручной установки OptiScaler удалены".into(),
                        logs,
                    })
                }
                Ok(false) => {
                    let rollback = tx.rollback();
                    drop(rollback);
                    Err("Установленный OptiScaler в этой папке не найден".into())
                }
                Err(error) => {
                    let rollback = tx.rollback();
                    Err(match rollback {
                        Ok(()) => error,
                        Err(rollback_error) => {
                            format!("{error}. Откат выполнен не полностью: {rollback_error}")
                        }
                    })
                }
            }
        },
    )?
}

#[tauri::command]
pub(crate) async fn optiscaler_releases(
    app: AppHandle,
    channel: String,
    refresh: bool,
) -> Result<OptiReleasesResponse, String> {
    let base_dir = app
        .path()
        .app_local_data_dir()
        .map_err(|e| format!("Не удалось определить папку данных приложения: {e}"))?;
    tauri::async_runtime::spawn_blocking(move || load_releases_impl(&base_dir, &channel, refresh))
        .await
        .map_err(|e| format!("Ошибка фоновой задачи: {e}"))
}

/// Проверяет и возвращает папку установленной игры Steam по числовому AppID.
pub(crate) fn steam_opti_dir(id: &str, check_running: bool) -> Result<String, String> {
    let appid = id
        .parse::<u32>()
        .ok()
        .filter(|n| *n != 0 && n.to_string() == id)
        .ok_or("Недопустимый AppID Steam")?;
    #[cfg(windows)]
    if check_running {
        let running = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
            .open_subkey(format!(r"Software\Valve\Steam\Apps\{appid}"))
            .and_then(|key| key.get_value::<u32, _>("Running"))
            .unwrap_or(0);
        if running != 0 {
            return Err("Сначала закройте игру в Steam.".into());
        }
    }
    let steam = crate::luatools::resolve_steam_path(None);
    let game = crate::steam_library::scan_libraries(steam.as_deref(), None)?
        .games
        .into_iter()
        .find(|g| g.appid == u64::from(appid))
        .ok_or_else(|| format!("Игра Steam {appid} не установлена."))?;
    let root = Path::new(&game.game_dir)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let named = |p: &Path, name: &str| p.file_name().is_some_and(|s| s.eq_ignore_ascii_case(name));
    if !root.is_dir()
        || !root.parent().is_some_and(|p| {
            named(p, "common") && p.parent().is_some_and(|p| named(p, "steamapps"))
        })
    {
        return Err("Не удалось подтвердить папку игры Steam.".into());
    }
    Ok(game.game_dir)
}

/// Устанавливает комплект Scene Feed из умного контекстного меню.
pub(crate) fn install_scene_feed_quick(
    base_dir: &Path,
    game: &OptiInspectResult,
    proxy: &str,
    app: Option<&AppHandle>,
) -> Result<OptiQuickResult, String> {
    scene::install(base_dir, game, proxy, app)
}

/// Обновляет комплект Scene Feed из умного контекстного меню.
pub(crate) fn update_scene_feed_quick(
    base_dir: &Path,
    game: &OptiInspectResult,
    app: Option<&AppHandle>,
) -> Result<OptiQuickResult, String> {
    scene::update(base_dir, game, app)
}

#[tauri::command]
pub(crate) async fn optiscaler_scene_latest() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(scene::latest_tag)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn optiscaler_bridge_latest() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(|| {
        unity::release_asset(
            "cdozdil/UnityUpscalerBridge",
            "latest",
            "UnityUpscalerBridge-",
            ".zip",
        )
        .map(|v| v.0)
    })
    .await
    .map_err(cache::err)?
}

#[tauri::command]
pub(crate) async fn optiscaler_scene_update(
    app: AppHandle,
    exe: String,
) -> Result<OptiQuickResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _token = begin_install();
        let game = inspect_game_impl(&exe)?;
        if game.selected_exe.as_deref() != Some(&exe)
            || game.installed_channel.as_deref() != Some(scene::CHANNEL)
        {
            return Err("Выбранный EXE или комплект изменился. Обновите список игр.".into());
        }
        scene::update(
            &app.path().app_local_data_dir().map_err(|e| e.to_string())?,
            &game,
            Some(&app),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn optiscaler_scene_feed(
    app: AppHandle,
    exe: String,
    proxy: String,
) -> Result<OptiQuickResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _token = begin_install();
        let game = inspect_game_impl(&exe)?;
        if game.selected_exe.as_deref() != Some(&exe) {
            return Err("Проверьте выбранный EXE.".into());
        }
        scene::install(
            &app.path().app_local_data_dir().map_err(|e| e.to_string())?,
            &game,
            &proxy,
            Some(&app),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn optiscaler_inspect(
    path: String,
    selected_exe: Option<String>,
) -> Result<OptiInspectResult, String> {
    tauri::async_runtime::spawn_blocking(move || scene::inspect(&path, selected_exe.as_deref()))
        .await
        .map_err(|e| format!("Ошибка фоновой задачи: {e}"))?
}

fn push_launcher_game(
    out: &mut Vec<OptiLauncherGame>,
    seen: &mut HashSet<String>,
    launcher: &str,
    launcher_name: &str,
    name: String,
    dir: PathBuf,
    app_id: Option<String>,
) {
    if !dir.is_dir() {
        return;
    }
    let clean_dir = display_path(&dir).trim_end_matches(['\\', '/']).to_string();
    if clean_dir.is_empty() {
        return;
    }
    let key = clean_dir.to_ascii_lowercase();
    if !seen.insert(key) {
        return;
    }
    let clean_name = name.trim().to_string();
    let final_name = if clean_name.is_empty() {
        dir.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| clean_dir.clone())
    } else {
        clean_name
    };
    out.push(OptiLauncherGame {
        launcher: launcher.to_string(),
        launcher_name: launcher_name.to_string(),
        name: final_name,
        game_dir: clean_dir,
        app_id,
    });
}

fn available_drive_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for letter in b'C'..=b'Z' {
        let p = PathBuf::from(format!("{}:\\", letter as char));
        if p.is_dir() {
            roots.push(p);
        }
    }
    roots
}

fn scan_epic_games(out: &mut Vec<OptiLauncherGame>, seen: &mut HashSet<String>) {
    let program_data = std::env::var("PROGRAMDATA").unwrap_or_else(|_| "C:\\ProgramData".into());
    let manifests_dir = PathBuf::from(program_data)
        .join("Epic")
        .join("EpicGamesLauncher")
        .join("Data")
        .join("Manifests");
    let Ok(entries) = fs::read_dir(&manifests_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("item"))
        {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        if val
            .get("bIsIncompleteInstall")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            continue;
        }
        let app_name = val.get("AppName").and_then(|v| v.as_str()).unwrap_or("");
        let main_app = val
            .get("MainGameAppName")
            .and_then(|v| v.as_str())
            .unwrap_or(app_name);
        if !app_name.is_empty() && !main_app.is_empty() && !app_name.eq_ignore_ascii_case(main_app)
        {
            continue;
        }
        let Some(install_loc) = val.get("InstallLocation").and_then(|v| v.as_str()) else {
            continue;
        };
        let display_name = val
            .get("DisplayName")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        push_launcher_game(
            out,
            seen,
            "epic",
            "Epic Games",
            display_name,
            PathBuf::from(install_loc),
            if app_name.is_empty() {
                None
            } else {
                Some(app_name.to_string())
            },
        );
    }
}

fn parse_xbox_display_name(dir: &Path) -> Option<String> {
    let cfg_path = dir.join("MicrosoftGame.config");
    let text = fs::read_to_string(cfg_path).ok()?;
    for attr in ["DefaultDisplayName=\"", "DisplayName=\""] {
        if let Some(pos) = text.find(attr) {
            let rest = &text[pos + attr.len()..];
            if let Some(end) = rest.find('"') {
                let name = rest[..end].trim();
                if !name.is_empty() && !name.starts_with("ms-resource:") {
                    return Some(name.to_string());
                }
            }
        }
    }
    None
}

fn scan_xbox_games(
    drives: &[PathBuf],
    out: &mut Vec<OptiLauncherGame>,
    seen: &mut HashSet<String>,
) {
    for drive in drives {
        let xbox_root = drive.join("XboxGames");
        let Ok(entries) = fs::read_dir(&xbox_root) else {
            continue;
        };
        for entry in entries.flatten() {
            let folder = entry.path();
            if !folder.is_dir() {
                continue;
            }
            let content_dir = folder.join("Content");
            let target_dir = if content_dir.is_dir() {
                content_dir
            } else {
                folder.clone()
            };
            let folder_name = folder
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let name = parse_xbox_display_name(&target_dir).unwrap_or(folder_name);
            push_launcher_game(
                out,
                seen,
                "xbox",
                "Xbox / Game Pass",
                name,
                target_dir,
                None,
            );
        }
    }
}

fn scan_dir_children_as_launcher(
    parent: &Path,
    launcher: &str,
    launcher_name: &str,
    out: &mut Vec<OptiLauncherGame>,
    seen: &mut HashSet<String>,
) {
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || is_skipped_dir(&name) {
            continue;
        }
        push_launcher_game(out, seen, launcher, launcher_name, name, path, None);
    }
}

#[cfg(windows)]
fn scan_registry_launchers(out: &mut Vec<OptiLauncherGame>, seen: &mut HashSet<String>) {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    use winreg::RegKey;

    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);

    for key_path in [
        "SOFTWARE\\WOW6432Node\\GOG.com\\Games",
        "SOFTWARE\\GOG.com\\Games",
    ] {
        if let Ok(games_key) = hklm.open_subkey(key_path) {
            for sub in games_key.enum_keys().flatten() {
                if let Ok(item) = games_key.open_subkey(&sub) {
                    let path_str: String = item.get_value("path").unwrap_or_default();
                    if path_str.trim().is_empty() {
                        continue;
                    }
                    let name: String = item
                        .get_value("gameName")
                        .or_else(|_| item.get_value("GAMENAME"))
                        .unwrap_or_default();
                    let game_id: Option<String> = item.get_value("gameID").ok();
                    push_launcher_game(
                        out,
                        seen,
                        "gog",
                        "GOG Galaxy",
                        name,
                        PathBuf::from(path_str),
                        game_id,
                    );
                }
            }
        }
    }

    if let Ok(ubi_key) = hklm.open_subkey("SOFTWARE\\WOW6432Node\\Ubisoft\\Launcher\\Installs") {
        for sub in ubi_key.enum_keys().flatten() {
            if let Ok(item) = ubi_key.open_subkey(&sub) {
                let path_str: String = item.get_value("InstallDir").unwrap_or_default();
                if path_str.trim().is_empty() {
                    continue;
                }
                let dir = PathBuf::from(path_str.trim());
                let name = dir
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                push_launcher_game(
                    out,
                    seen,
                    "ubisoft",
                    "Ubisoft Connect",
                    name,
                    dir,
                    Some(sub),
                );
            }
        }
    }

    for key_path in [
        "SOFTWARE\\WOW6432Node\\Electronic Arts",
        "SOFTWARE\\Electronic Arts",
        "SOFTWARE\\EA Games",
    ] {
        if let Ok(ea_key) = hklm.open_subkey(key_path) {
            for sub in ea_key.enum_keys().flatten() {
                if let Ok(item) = ea_key.open_subkey(&sub) {
                    let path_str: String = item
                        .get_value("Install Dir")
                        .or_else(|_| item.get_value("InstallDir"))
                        .unwrap_or_default();
                    if path_str.trim().is_empty() {
                        continue;
                    }
                    let name: String = item.get_value("DisplayName").unwrap_or(sub);
                    push_launcher_game(
                        out,
                        seen,
                        "ea",
                        "EA App",
                        name,
                        PathBuf::from(path_str.trim()),
                        None,
                    );
                }
            }
        }
    }

    if let Ok(rs_key) = hklm.open_subkey("SOFTWARE\\WOW6432Node\\Rockstar Games") {
        for sub in rs_key.enum_keys().flatten() {
            let lower = sub.to_ascii_lowercase();
            if lower.contains("launcher") || lower.contains("social club") {
                continue;
            }
            if let Ok(item) = rs_key.open_subkey(&sub) {
                let path_str: String = item
                    .get_value("InstallFolder")
                    .or_else(|_| item.get_value("InstallFolderSteam"))
                    .unwrap_or_default();
                if path_str.trim().is_empty() {
                    continue;
                }
                push_launcher_game(
                    out,
                    seen,
                    "rockstar",
                    "Rockstar Games",
                    sub,
                    PathBuf::from(path_str.trim()),
                    None,
                );
            }
        }
    }
}

enum LauncherTask {
    Epic,
    #[cfg(windows)]
    Registry,
    Xbox,
    Dir {
        parent: PathBuf,
        launcher: &'static str,
        launcher_name: &'static str,
    },
}

fn scan_launchers_impl(extra_library: Option<&str>) -> Vec<OptiLauncherGame> {
    let drives = available_drive_roots();
    let mut tasks = vec![LauncherTask::Epic];
    #[cfg(windows)]
    tasks.push(LauncherTask::Registry);
    tasks.push(LauncherTask::Xbox);

    let mut seen_dirs = HashSet::new();
    let mut push_dir = |tasks: &mut Vec<LauncherTask>,
                        parent: PathBuf,
                        launcher: &'static str,
                        launcher_name: &'static str| {
        let key = parent.to_string_lossy().to_ascii_lowercase();
        if seen_dirs.insert(key) {
            tasks.push(LauncherTask::Dir {
                parent,
                launcher,
                launcher_name,
            });
        }
    };
    for drive in &drives {
        push_dir(&mut tasks, drive.join("GOG Games"), "gog", "GOG Galaxy");
        push_dir(&mut tasks, drive.join("EA Games"), "ea", "EA App");
        push_dir(&mut tasks, drive.join("Origin Games"), "ea", "EA App");
        push_dir(
            &mut tasks,
            drive.join("Program Files").join("EA Games"),
            "ea",
            "EA App",
        );
        push_dir(
            &mut tasks,
            drive.join("Ubisoft"),
            "ubisoft",
            "Ubisoft Connect",
        );
        push_dir(
            &mut tasks,
            drive
                .join("Program Files (x86)")
                .join("Ubisoft")
                .join("Ubisoft Game Launcher")
                .join("games"),
            "ubisoft",
            "Ubisoft Connect",
        );
    }
    if let Some(extra) = extra_library.map(str::trim).filter(|s| !s.is_empty()) {
        let extra_path = PathBuf::from(extra);
        if extra_path.is_dir() && crate::steam_library::normalized_library(&extra_path).is_none() {
            push_dir(&mut tasks, extra_path, "custom", "Папка пользователя");
        }
    }

    let groups = crate::http_pool::parallel_map(&tasks, 4, |task| {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        match task {
            LauncherTask::Epic => scan_epic_games(&mut out, &mut seen),
            #[cfg(windows)]
            LauncherTask::Registry => scan_registry_launchers(&mut out, &mut seen),
            LauncherTask::Xbox => scan_xbox_games(&drives, &mut out, &mut seen),
            LauncherTask::Dir {
                parent,
                launcher,
                launcher_name,
            } => {
                scan_dir_children_as_launcher(parent, launcher, launcher_name, &mut out, &mut seen)
            }
        }
        out
    });

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for group in groups {
        for game in group {
            let key = game.game_dir.to_ascii_lowercase();
            if seen.insert(key) {
                out.push(game);
            }
        }
    }

    out.sort_by(|a, b| {
        a.launcher_name.cmp(&b.launcher_name).then_with(|| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
        })
    });
    out
}

#[tauri::command]
pub(crate) async fn optiscaler_scan_launchers(
    extra_library: Option<String>,
) -> Result<Vec<OptiLauncherGame>, String> {
    tauri::async_runtime::spawn_blocking(move || scan_launchers_impl(extra_library.as_deref()))
        .await
        .map_err(|e| format!("Ошибка фоновой задачи: {e}"))
}

#[tauri::command]
pub(crate) async fn optiscaler_scan_badges(
    game_dirs: Vec<String>,
) -> Result<Vec<OptiGameBadge>, String> {
    tauri::async_runtime::spawn_blocking(move || scan_badges_impl(&game_dirs))
        .await
        .map_err(|e| format!("Ошибка фоновой задачи: {e}"))
}

#[tauri::command]
pub(crate) async fn optiscaler_install(
    app: AppHandle,
    request: OptiInstallRequest,
) -> Result<OptiActionResult, String> {
    let base_dir = app
        .path()
        .app_local_data_dir()
        .map_err(|e| format!("Не удалось определить папку данных приложения: {e}"))?;
    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        install_optiscaler_impl(&base_dir, &request, Some(&app_handle))
    })
    .await
    .map_err(|e| format!("Ошибка фоновой задачи: {e}"))?
}

#[tauri::command]
pub(crate) fn optiscaler_cancel_install() -> Result<(), String> {
    CANCEL_GENERATION.fetch_add(1, Ordering::SeqCst);
    Ok(())
}

#[tauri::command]
pub(crate) async fn optiscaler_save_config(
    request: OptiSaveConfigRequest,
) -> Result<OptiActionResult, String> {
    tauri::async_runtime::spawn_blocking(move || save_config_impl(&request))
        .await
        .map_err(|e| format!("Ошибка фоновой задачи: {e}"))?
}

#[tauri::command]
pub(crate) async fn optiscaler_uninstall(exe_path: String) -> Result<OptiActionResult, String> {
    tauri::async_runtime::spawn_blocking(move || uninstall_optiscaler_impl(&exe_path))
        .await
        .map_err(|e| format!("Ошибка фоновой задачи: {e}"))?
}

fn patch_load_asi_plugins(base: &str, enabled: bool) -> String {
    let target_val = if enabled { "true" } else { "auto" };
    let mut output: Vec<String> = Vec::new();
    let mut replaced = false;
    let mut in_plugins_section = false;

    for line in base.lines() {
        let trimmed = line.trim_start_matches('\u{feff}').trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_plugins_section && !replaced {
                output.push(format!("LoadAsiPlugins={target_val}"));
                replaced = true;
            }
            let section_name = trimmed[1..trimmed.len() - 1].trim();
            in_plugins_section = section_name.eq_ignore_ascii_case("Plugins");
            output.push(line.to_string());
            continue;
        }
        if in_plugins_section
            && !trimmed.is_empty()
            && !trimmed.starts_with(';')
            && !trimmed.starts_with('#')
        {
            if let Some((k, _)) = trimmed.split_once('=') {
                if k.trim().eq_ignore_ascii_case("LoadAsiPlugins") {
                    output.push(format!("LoadAsiPlugins={target_val}"));
                    replaced = true;
                    continue;
                }
            }
        }
        output.push(line.to_string());
    }

    if in_plugins_section && !replaced {
        output.push(format!("LoadAsiPlugins={target_val}"));
        replaced = true;
    }

    if !replaced {
        if !output.last().is_some_and(|l| l.is_empty()) {
            output.push(String::new());
        }
        output.push("[Plugins]".to_string());
        output.push(format!("LoadAsiPlugins={target_val}"));
    }

    let mut joined = output.join("\r\n");
    if !joined.ends_with("\r\n") {
        joined.push_str("\r\n");
    }
    joined
}

fn set_load_asi_plugins_in_ini(ini_path: &Path, enabled: bool) -> Result<(), String> {
    let base = fs::read_to_string(ini_path).unwrap_or_else(|_| DEFAULT_OPTISCALER_INI.to_string());
    let joined = patch_load_asi_plugins(&base, enabled);
    crate::durable::write(ini_path, joined.as_bytes())
        .map_err(|e| format!("Не удалось обновить {INI_FILE}: {e}"))
}

fn mfg_releases_cache_path(base_dir: &Path) -> PathBuf {
    base_dir
        .join("optiscaler")
        .join("releases-mfg-unlocker.json")
}

fn fetch_mfg_github_releases(base_dir: &Path) -> Result<Vec<OptiRelease>, String> {
    let url = "https://api.github.com/repos/dashdogy/MFG-Unlocker/releases?per_page=20";
    let client = http_client(15)?;
    let response = client
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Не удалось получить релизы MFG-Unlocker с GitHub: {e}"))?;

    let mut bytes = Vec::new();
    response
        .take(MAX_RELEASE_JSON_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Ошибка чтения ответа GitHub: {e}"))?;
    if bytes.len() > MAX_RELEASE_JSON_BYTES {
        return Err("Ответ GitHub превышает допустимый размер".into());
    }

    let raw: Vec<GitHubRelease> = serde_json::from_slice(&bytes)
        .map_err(|e| format!("Некорректный JSON MFG-Unlocker: {e}"))?;
    let plugins_cache = base_dir.join("optiscaler").join("plugins");

    let mut releases = Vec::new();
    for item in raw {
        if item.draft {
            continue;
        }
        let Some(asset) = item.assets.iter().find(|a| {
            let lower = a.name.to_ascii_lowercase();
            (lower.ends_with(".zip") || lower.ends_with(".7z"))
                && !lower.contains("source")
                && is_allowed_download_url(&a.browser_download_url)
        }) else {
            continue;
        };
        let Ok(meta) = asset_meta(asset) else {
            continue;
        };
        let cached = plugins_cache.join(sanitize_filename(&asset.name)).is_file();
        releases.push(OptiRelease {
            tag: item.tag_name.clone(),
            name: item
                .name
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| item.tag_name.clone()),
            channel: "mfg".to_string(),
            published_at: item.published_at.unwrap_or_default(),
            prerelease: item.prerelease,
            asset_name: asset.name.clone(),
            download_url: asset.browser_download_url.clone(),
            size: asset.size,
            cached,
            digest: Some(format!("sha256:{}", meta.digest)),
        });
    }
    Ok(releases)
}

fn load_cached_mfg_releases(base_dir: &Path) -> Option<(Vec<OptiRelease>, bool)> {
    let path = mfg_releases_cache_path(base_dir);
    let meta = fs::metadata(&path).ok()?;
    let fresh = meta
        .modified()
        .ok()
        .and_then(|m| m.elapsed().ok())
        .is_some_and(|age| age < Duration::from_secs(15 * 60));
    let content = fs::read_to_string(&path).ok()?;
    let mut releases: Vec<OptiRelease> = serde_json::from_str(&content).ok()?;
    let plugins_cache = base_dir.join("optiscaler").join("plugins");
    for item in &mut releases {
        item.cached = plugins_cache
            .join(sanitize_filename(&item.asset_name))
            .is_file();
        if let Some(digest) = item.digest.as_deref() {
            let _ = remember_asset_meta(&item.download_url, digest, item.size);
        }
    }
    Some((releases, fresh))
}

fn save_cached_mfg_releases(base_dir: &Path, releases: &[OptiRelease]) {
    let path = mfg_releases_cache_path(base_dir);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
        if let Ok(mut temp) = tempfile::NamedTempFile::new_in(parent) {
            if let Ok(json) = serde_json::to_vec_pretty(releases) {
                if temp.write_all(&json).is_ok() {
                    let _ = temp.persist(&path);
                }
            }
        }
    }
}

pub(crate) fn load_mfg_releases_impl(base_dir: &Path, refresh: bool) -> OptiReleasesResponse {
    if !refresh {
        if let Some((cached, fresh)) = load_cached_mfg_releases(base_dir) {
            if fresh && !cached.is_empty() {
                return OptiReleasesResponse {
                    channel: "mfg".to_string(),
                    releases: cached,
                    source: "cache",
                    stale: false,
                    error: None,
                };
            }
        }
    }
    match fetch_mfg_github_releases(base_dir) {
        Ok(releases) => {
            if !releases.is_empty() {
                save_cached_mfg_releases(base_dir, &releases);
            }
            OptiReleasesResponse {
                channel: "mfg".to_string(),
                releases,
                source: "github",
                stale: false,
                error: None,
            }
        }
        Err(err) => {
            if let Some((cached, _)) = load_cached_mfg_releases(base_dir) {
                if !cached.is_empty() {
                    return OptiReleasesResponse {
                        channel: "mfg".to_string(),
                        releases: cached,
                        source: "cache",
                        stale: true,
                        error: Some(err),
                    };
                }
            }
            OptiReleasesResponse {
                channel: "mfg".to_string(),
                releases: Vec::new(),
                source: "error",
                stale: true,
                error: Some(err),
            }
        }
    }
}

fn bridge_releases_cache_path(base_dir: &Path) -> PathBuf {
    base_dir
        .join("optiscaler")
        .join("releases-unity-bridge.json")
}

fn pick_bridge_asset(assets: &[GitHubAsset]) -> Option<&GitHubAsset> {
    assets.iter().find(|asset| {
        let lower = asset.name.to_ascii_lowercase();
        asset.name.starts_with("UnityUpscalerBridge-")
            && lower.ends_with(".zip")
            && !lower.contains("source")
            && is_allowed_download_url(&asset.browser_download_url)
    })
}

fn fetch_bridge_github_releases(base_dir: &Path) -> Result<Vec<OptiRelease>, String> {
    let url = "https://api.github.com/repos/cdozdil/UnityUpscalerBridge/releases?per_page=20";
    let client = http_client(15)?;
    let response = client
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Не удалось получить релизы UnityUpscalerBridge с GitHub: {e}"))?;

    let mut bytes = Vec::new();
    response
        .take(MAX_RELEASE_JSON_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Ошибка чтения ответа GitHub: {e}"))?;
    if bytes.len() > MAX_RELEASE_JSON_BYTES {
        return Err("Ответ GitHub превышает допустимый размер".into());
    }

    let raw: Vec<GitHubRelease> = serde_json::from_slice(&bytes)
        .map_err(|e| format!("Некорректный JSON UnityUpscalerBridge: {e}"))?;
    let archive_cache = base_dir.join("optiscaler").join("archives").join("unity");

    let mut releases = Vec::new();
    for item in raw {
        if item.draft {
            continue;
        }
        let Some(asset) = pick_bridge_asset(&item.assets) else {
            continue;
        };
        let Ok(meta) = asset_meta(asset) else {
            continue;
        };
        let cached = archive_cache.join(&meta.digest).is_file();
        releases.push(OptiRelease {
            tag: item.tag_name.clone(),
            name: item
                .name
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| item.tag_name.clone()),
            channel: "bridge".to_string(),
            published_at: item.published_at.unwrap_or_default(),
            prerelease: item.prerelease,
            asset_name: asset.name.clone(),
            download_url: asset.browser_download_url.clone(),
            size: asset.size,
            cached,
            digest: Some(format!("sha256:{}", meta.digest)),
        });
    }
    Ok(releases)
}

fn load_cached_bridge_releases(base_dir: &Path) -> Option<(Vec<OptiRelease>, bool)> {
    let path = bridge_releases_cache_path(base_dir);
    let meta = fs::metadata(&path).ok()?;
    let fresh = meta
        .modified()
        .ok()
        .and_then(|m| m.elapsed().ok())
        .is_some_and(|age| age < Duration::from_secs(15 * 60));
    let content = fs::read_to_string(&path).ok()?;
    let mut releases: Vec<OptiRelease> = serde_json::from_str(&content).ok()?;
    let archive_cache = base_dir.join("optiscaler").join("archives").join("unity");
    for item in &mut releases {
        item.cached = item
            .digest
            .as_deref()
            .and_then(crate::download::normalize_sha256)
            .is_some_and(|digest| archive_cache.join(digest).is_file());
        if let Some(digest) = item.digest.as_deref() {
            let _ = remember_asset_meta(&item.download_url, digest, item.size);
        }
    }
    Some((releases, fresh))
}

fn save_cached_bridge_releases(base_dir: &Path, releases: &[OptiRelease]) {
    let path = bridge_releases_cache_path(base_dir);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
        if let Ok(mut temp) = tempfile::NamedTempFile::new_in(parent) {
            if let Ok(json) = serde_json::to_vec_pretty(releases) {
                if temp.write_all(&json).is_ok() {
                    let _ = temp.persist(&path);
                }
            }
        }
    }
}

pub(crate) fn load_bridge_releases_impl(base_dir: &Path, refresh: bool) -> OptiReleasesResponse {
    if !refresh {
        if let Some((cached, fresh)) = load_cached_bridge_releases(base_dir) {
            if fresh && !cached.is_empty() {
                return OptiReleasesResponse {
                    channel: "bridge".to_string(),
                    releases: cached,
                    source: "cache",
                    stale: false,
                    error: None,
                };
            }
        }
    }
    match fetch_bridge_github_releases(base_dir) {
        Ok(releases) => {
            if !releases.is_empty() {
                save_cached_bridge_releases(base_dir, &releases);
            }
            OptiReleasesResponse {
                channel: "bridge".to_string(),
                releases,
                source: "github",
                stale: false,
                error: None,
            }
        }
        Err(err) => {
            if let Some((cached, _)) = load_cached_bridge_releases(base_dir) {
                if !cached.is_empty() {
                    return OptiReleasesResponse {
                        channel: "bridge".to_string(),
                        releases: cached,
                        source: "cache",
                        stale: true,
                        error: Some(err),
                    };
                }
            }
            OptiReleasesResponse {
                channel: "bridge".to_string(),
                releases: Vec::new(),
                source: "error",
                stale: true,
                error: Some(err),
            }
        }
    }
}

#[tauri::command]
pub(crate) async fn optiscaler_bridge_releases(
    app: AppHandle,
    refresh: bool,
) -> Result<OptiReleasesResponse, String> {
    let base_dir = app
        .path()
        .app_local_data_dir()
        .map_err(|e| format!("Не удалось определить папку данных приложения: {e}"))?;
    tauri::async_runtime::spawn_blocking(move || load_bridge_releases_impl(&base_dir, refresh))
        .await
        .map_err(|e| format!("Ошибка фоновой задачи: {e}"))
}

fn fetch_latest_mfg_unlocker_asset() -> Result<(String, String, String, AssetMeta), String> {
    let url = "https://api.github.com/repos/dashdogy/MFG-Unlocker/releases?per_page=5";
    let client = http_client(15)?;
    let response = client
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Не удалось получить релиз MFG-Unlocker с GitHub: {e}"))?;
    let mut bytes = Vec::new();
    response
        .take(MAX_RELEASE_JSON_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Ошибка чтения ответа GitHub: {e}"))?;
    let releases: Vec<GitHubRelease> = serde_json::from_slice(&bytes)
        .map_err(|e| format!("Некорректный JSON MFG-Unlocker: {e}"))?;
    for rel in releases {
        if rel.draft {
            continue;
        }
        if let Some(asset) = rel.assets.iter().find(|a| {
            let lower = a.name.to_ascii_lowercase();
            (lower.ends_with(".zip") || lower.ends_with(".7z"))
                && !lower.contains("source")
                && is_allowed_download_url(&a.browser_download_url)
        }) {
            let Ok(meta) = asset_meta(asset) else {
                continue;
            };
            return Ok((
                rel.tag_name,
                asset.name.clone(),
                asset.browser_download_url.clone(),
                meta,
            ));
        }
    }
    Err("Не найден архив релиза MFG-Unlocker на GitHub".into())
}

fn install_mfg_unlocker_from_archive(
    install_dir: &Path,
    archive_path: &Path,
    version_label: &str,
) -> Result<OptiActionResult, String> {
    if let Some(old) = read_manifest(install_dir) {
        return profiles::addon(
            install_dir,
            &old,
            archive_path,
            version_label,
            true,
            "fakemichau",
        );
    }
    let staging = cache::unpack(cache::base(), archive_path, "mfg")?;
    let dll_path = unity::exact(staging.path(), &["MFGUnlocker.dll", "MFGUnlocker.asi"])?;
    let asi_name = "MFGUnlocker.asi";
    let rel_asi = Path::new("optiscaler/plugins").join(asi_name);
    let rel_version = Path::new("optiscaler/plugins/.mfg-unlocker-version");
    let ini_path = install_dir.join(INI_FILE);
    let ini_content =
        fs::read_to_string(&ini_path).unwrap_or_else(|_| DEFAULT_OPTISCALER_INI.to_string());
    let patched_ini = patch_load_asi_plugins(&ini_content, true);

    let mut tx = DirTransaction::begin(install_dir)?;
    let result = (|| -> Result<(), String> {
        tx.copy_from(&rel_asi, &dll_path)?;
        tx.write_bytes(rel_version, version_label.trim().as_bytes())?;
        tx.write_bytes(Path::new(INI_FILE), patched_ini.as_bytes())?;
        Ok(())
    })();
    match result {
        Ok(()) => tx.commit()?,
        Err(error) => {
            let rollback = tx.rollback();
            return Err(match rollback {
                Ok(()) => error,
                Err(rollback_error) => {
                    format!("{error}. Откат выполнен не полностью: {rollback_error}")
                }
            });
        }
    }

    Ok(OptiActionResult {
        success: true,
        message: format!(
            "MFG Unlocker {version_label} установлен как {asi_name} (LoadAsiPlugins=true)"
        ),
        logs: vec![
            format!("Установлен плагин: optiscaler\\plugins\\{asi_name}"),
            "Включён LoadAsiPlugins=true в OptiScaler.ini".into(),
        ],
    })
}

pub(crate) fn install_mfg_unlocker_impl(
    base_dir: &Path,
    exe_path: &str,
    version: Option<String>,
    asset_name_opt: Option<String>,
    download_url_opt: Option<String>,
    digest: Option<&str>,
    app: Option<&AppHandle>,
) -> Result<OptiActionResult, String> {
    let _token = begin_install();
    unity::reject_single(Path::new(exe_path.trim()))?;
    let path = PathBuf::from(exe_path.trim());
    crate::safe_path::validate_absolute(&path)?;
    let install_dir = if path.is_file() {
        path.parent()
            .ok_or("Не удалось определить папку установки")?
            .to_path_buf()
    } else if path.is_dir() {
        path
    } else {
        return Err("Указанный путь игры не найден".into());
    };

    crate::jobs::run(
        &[install_dir.clone(), base_dir.to_path_buf()],
        "Установка MFG Unlocker",
        || -> Result<OptiActionResult, String> {
            let plugins_cache = base_dir.join("optiscaler").join("plugins");
            fs::create_dir_all(&plugins_cache)
                .map_err(|e| format!("Не удалось создать папку кэша плагинов: {e}"))?;

            let (tag, asset_name, url, meta) = match (asset_name_opt, download_url_opt) {
                (Some(an), Some(u)) if !an.trim().is_empty() && is_allowed_download_url(&u) => {
                    let tag = version
                        .filter(|v| !v.trim().is_empty())
                        .unwrap_or_else(|| an.clone());
                    if let Some((repo, _, _)) = parse_release_url(&u) {
                        if repo != "dashdogy/MFG-Unlocker" {
                            return Err(
                                "Ссылка релиза не соответствует репозиторию MFG-Unlocker".into()
                            );
                        }
                    }
                    let cached_zip = plugins_cache.join(sanitize_filename(&an));
                    let meta = resolve_asset_meta_cached(&u, &an, digest, &cached_zip, base_dir)?;
                    (tag, an, u, meta)
                }
                _ => {
                    emit_progress(
                        app,
                        "download",
                        "Поиск последнего релиза MFG-Unlocker…",
                        0,
                        0,
                        0.0,
                    );
                    match fetch_latest_mfg_unlocker_asset() {
                        Ok(res) => res,
                        Err(err) => {
                            let cached = fs::read_dir(&plugins_cache)
                                .ok()
                                .into_iter()
                                .flatten()
                                .flatten()
                                .map(|e| e.path())
                                .find(|p| {
                                    p.is_file()
                                        && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                                            n.to_ascii_lowercase().starts_with("mfgunlocker")
                                        })
                                        && crate::download::read_sha256_sidecar(p)
                                            .and_then(|digest| {
                                                cached_archive_matches(p, &digest).ok()
                                            })
                                            .unwrap_or(false)
                                });
                            if let Some(local_zip) = cached {
                                return install_mfg_unlocker_from_archive(
                                    &install_dir,
                                    &local_zip,
                                    "(кэш)",
                                );
                            }
                            return Err(err);
                        }
                    }
                }
            };

            let cached_zip = plugins_cache.join(sanitize_filename(&asset_name));
            ensure_archive_cached(&url, &cached_zip, app, &asset_name, &meta)?;
            emit_progress(
                app,
                "install",
                format!("Установка MFGUnlocker.asi ({tag})…"),
                0,
                0,
                0.0,
            );
            install_mfg_unlocker_from_archive(&install_dir, &cached_zip, &tag)
        },
    )?
}

fn uninstall_mfg_unlocker_impl(exe_path: &str) -> Result<OptiActionResult, String> {
    unity::reject_single(Path::new(exe_path.trim()))?;
    let path = PathBuf::from(exe_path.trim());
    crate::safe_path::validate_absolute(&path)?;
    let install_dir = if path.is_file() {
        path.parent()
            .ok_or("Не удалось определить папку установки")?
            .to_path_buf()
    } else if path.is_dir() {
        path
    } else {
        return Err("Указанный путь игры не найден".into());
    };

    crate::jobs::run(
        std::slice::from_ref(&install_dir),
        "Удаление MFG Unlocker",
        || {
            let plugins_dir = install_dir.join("optiscaler").join("plugins");
            let target_rel = Path::new("optiscaler/plugins/MFGUnlocker.asi");
            let version_rel = Path::new("optiscaler/plugins/.mfg-unlocker-version");
            let mut tx = DirTransaction::begin(&install_dir)?;
            let result = (|| -> Result<OptiActionResult, String> {
                if install_dir.join(target_rel).is_file() {
                    tx.remove_file(target_rel)?;
                }
                if install_dir.join(version_rel).is_file() {
                    tx.remove_file(version_rel)?;
                }
                let has_other_asi = plugins_dir.is_dir()
                    && fs::read_dir(&plugins_dir)
                        .ok()
                        .into_iter()
                        .flatten()
                        .flatten()
                        .any(|e| {
                            let name = e.file_name();
                            let name = name.to_string_lossy();
                            !name.eq_ignore_ascii_case("MFGUnlocker.asi")
                                && !name.eq_ignore_ascii_case(".mfg-unlocker-version")
                                && e.path()
                                    .extension()
                                    .is_some_and(|ext| ext.eq_ignore_ascii_case("asi"))
                        });
                if !has_other_asi {
                    tx.schedule_cleanup_dir(Path::new("optiscaler/plugins"));
                    let ini_path = install_dir.join(INI_FILE);
                    if ini_path.is_file() {
                        let base = fs::read_to_string(&ini_path)
                            .unwrap_or_else(|_| DEFAULT_OPTISCALER_INI.to_string());
                        let patched = patch_load_asi_plugins(&base, false);
                        tx.write_bytes(Path::new(INI_FILE), patched.as_bytes())?;
                    }
                }
                if let Some(mut manifest) = read_manifest(&install_dir) {
                    manifest.installed_files.retain(|f| {
                        !f.eq_ignore_ascii_case("optiscaler/plugins/MFGUnlocker.asi")
                            && !f.eq_ignore_ascii_case("optiscaler/plugins/.mfg-unlocker-version")
                    });
                    let json = serde_json::to_vec_pretty(&manifest)
                        .map_err(|e| format!("Ошибка сериализации манифеста: {e}"))?;
                    tx.write_bytes(Path::new(MANIFEST_FILE), &json)?;
                }

                Ok(OptiActionResult {
                    success: true,
                    message: "Плагин MFG Unlocker удалён".into(),
                    logs: vec!["Удалён файл optiscaler\\plugins\\MFGUnlocker.asi".into()],
                })
            })();
            match result {
                Ok(action) => {
                    tx.commit()?;
                    Ok(action)
                }
                Err(error) => {
                    let rollback = tx.rollback();
                    Err(match rollback {
                        Ok(()) => error,
                        Err(rollback_error) => {
                            format!("{error}. Откат выполнен не полностью: {rollback_error}")
                        }
                    })
                }
            }
        },
    )?
}

#[tauri::command]
pub(crate) async fn optiscaler_mfg_releases(
    app: AppHandle,
    refresh: bool,
) -> Result<OptiReleasesResponse, String> {
    let base_dir = app
        .path()
        .app_local_data_dir()
        .map_err(|e| format!("Не удалось определить папку данных приложения: {e}"))?;
    tauri::async_runtime::spawn_blocking(move || load_mfg_releases_impl(&base_dir, refresh))
        .await
        .map_err(|e| format!("Ошибка фоновой задачи: {e}"))
}

#[tauri::command]
pub(crate) async fn optiscaler_install_mfg_unlocker(
    app: AppHandle,
    exe_path: String,
    version: Option<String>,
    asset_name: Option<String>,
    download_url: Option<String>,
    digest: Option<String>,
) -> Result<OptiActionResult, String> {
    let base_dir = app
        .path()
        .app_local_data_dir()
        .map_err(|e| format!("Не удалось определить папку данных приложения: {e}"))?;
    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        install_mfg_unlocker_impl(
            &base_dir,
            &exe_path,
            version,
            asset_name,
            download_url,
            digest.as_deref(),
            Some(&app_handle),
        )
    })
    .await
    .map_err(|e| format!("Ошибка фоновой задачи: {e}"))?
}

#[tauri::command]
pub(crate) async fn optiscaler_uninstall_mfg_unlocker(
    exe_path: String,
) -> Result<OptiActionResult, String> {
    tauri::async_runtime::spawn_blocking(move || uninstall_mfg_unlocker_impl(&exe_path))
        .await
        .map_err(|e| format!("Ошибка фоновой задачи: {e}"))?
}

fn fetch_xefg_github_releases(base_dir: &Path, source: &str) -> Result<Vec<OptiRelease>, String> {
    let source = normalize_xefg_source(Some(source));
    let repo = xefg_repo(source);
    let url = format!("https://api.github.com/repos/{repo}/releases?per_page=20");
    let client = http_client(15)?;
    let response = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Не удалось получить релизы dlssg-to-xefg ({repo}) с GitHub: {e}"))?;

    let mut bytes = Vec::new();
    response
        .take(MAX_RELEASE_JSON_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Ошибка чтения ответа GitHub: {e}"))?;
    if bytes.len() > MAX_RELEASE_JSON_BYTES {
        return Err("Ответ GitHub превышает допустимый размер".into());
    }

    let raw: Vec<GitHubRelease> = serde_json::from_slice(&bytes)
        .map_err(|e| format!("Некорректный JSON dlssg-to-xefg: {e}"))?;
    let xefg_cache = xefg_cache_dir(base_dir, source);

    let mut releases = Vec::new();
    for item in raw {
        if item.draft {
            continue;
        }
        let Some(asset) = pick_xefg_asset(&item.assets, source) else {
            continue;
        };
        let Ok(meta) = asset_meta(asset) else {
            continue;
        };
        let cached = xefg_cache.join(sanitize_filename(&asset.name)).is_file();
        releases.push(OptiRelease {
            tag: item.tag_name.clone(),
            name: item
                .name
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| item.tag_name.clone()),
            channel: "xefg".to_string(),
            published_at: item.published_at.unwrap_or_default(),
            prerelease: item.prerelease,
            asset_name: asset.name.clone(),
            download_url: asset.browser_download_url.clone(),
            size: asset.size,
            cached,
            digest: Some(format!("sha256:{}", meta.digest)),
        });
    }
    Ok(releases)
}

fn load_cached_xefg_releases(base_dir: &Path, source: &str) -> Option<(Vec<OptiRelease>, bool)> {
    let source = normalize_xefg_source(Some(source));
    let path = xefg_releases_cache_path(base_dir, source);
    let meta = fs::metadata(&path).ok()?;
    let fresh = meta
        .modified()
        .ok()
        .and_then(|m| m.elapsed().ok())
        .is_some_and(|age| age < Duration::from_secs(15 * 60));
    let content = fs::read_to_string(&path).ok()?;
    let mut releases: Vec<OptiRelease> = serde_json::from_str(&content).ok()?;
    let xefg_cache = xefg_cache_dir(base_dir, source);
    for item in &mut releases {
        item.cached = xefg_cache
            .join(sanitize_filename(&item.asset_name))
            .is_file();
        if let Some(digest) = item.digest.as_deref() {
            let _ = remember_asset_meta(&item.download_url, digest, item.size);
        }
    }
    Some((releases, fresh))
}

fn save_cached_xefg_releases(base_dir: &Path, source: &str, releases: &[OptiRelease]) {
    let path = xefg_releases_cache_path(base_dir, source);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
        if let Ok(mut temp) = tempfile::NamedTempFile::new_in(parent) {
            if let Ok(json) = serde_json::to_vec_pretty(releases) {
                if temp.write_all(&json).is_ok() {
                    let _ = temp.persist(&path);
                }
            }
        }
    }
}

pub(crate) fn load_xefg_releases_impl(
    base_dir: &Path,
    refresh: bool,
    source: Option<&str>,
) -> OptiReleasesResponse {
    let source = normalize_xefg_source(source);
    if !refresh {
        if let Some((cached, fresh)) = load_cached_xefg_releases(base_dir, source) {
            if fresh && !cached.is_empty() {
                return OptiReleasesResponse {
                    channel: "xefg".to_string(),
                    releases: cached,
                    source: "cache",
                    stale: false,
                    error: None,
                };
            }
        }
    }
    match fetch_xefg_github_releases(base_dir, source) {
        Ok(releases) => {
            if !releases.is_empty() {
                save_cached_xefg_releases(base_dir, source, &releases);
            }
            OptiReleasesResponse {
                channel: "xefg".to_string(),
                releases,
                source: "github",
                stale: false,
                error: None,
            }
        }
        Err(err) => {
            if let Some((cached, _)) = load_cached_xefg_releases(base_dir, source) {
                if !cached.is_empty() {
                    return OptiReleasesResponse {
                        channel: "xefg".to_string(),
                        releases: cached,
                        source: "cache",
                        stale: true,
                        error: Some(err),
                    };
                }
            }
            OptiReleasesResponse {
                channel: "xefg".to_string(),
                releases: Vec::new(),
                source: "error",
                stale: true,
                error: Some(err),
            }
        }
    }
}

fn fetch_latest_xefg_asset(source: &str) -> Result<(String, String, String, AssetMeta), String> {
    let source = normalize_xefg_source(Some(source));
    let repo = xefg_repo(source);
    let url = format!("https://api.github.com/repos/{repo}/releases?per_page=5");
    let client = http_client(15)?;
    let response = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Не удалось получить релиз dlssg-to-xefg ({repo}) с GitHub: {e}"))?;
    let mut bytes = Vec::new();
    response
        .take(MAX_RELEASE_JSON_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Ошибка чтения ответа GitHub: {e}"))?;
    let releases: Vec<GitHubRelease> = serde_json::from_slice(&bytes)
        .map_err(|e| format!("Некорректный JSON dlssg-to-xefg: {e}"))?;
    for rel in releases {
        if rel.draft {
            continue;
        }
        if let Some(asset) = pick_xefg_asset(&rel.assets, source) {
            let Ok(meta) = asset_meta(asset) else {
                continue;
            };
            return Ok((
                rel.tag_name,
                asset.name.clone(),
                asset.browser_download_url.clone(),
                meta,
            ));
        }
    }
    Err("Не найден архив релиза dlssg-to-xefg на GitHub".into())
}

fn find_verified_cached_xefg(cache_dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(cache_dir).ok()?;
    let mut candidates: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let is_archive = path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("zip") || ext.eq_ignore_ascii_case("7z"));
        if !is_archive {
            continue;
        }
        let Some(digest) = crate::download::read_sha256_sidecar(&path) else {
            continue;
        };
        if !cached_archive_matches(&path, &digest).unwrap_or(false) {
            continue;
        }
        let modified = fs::metadata(&path)
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        candidates.push((modified, path));
    }
    candidates.sort_by_key(|a| std::cmp::Reverse(a.0));
    candidates.into_iter().next().map(|(_, path)| path)
}

fn install_xefg_from_archive(
    install_dir: &Path,
    archive_path: &Path,
    version_label: &str,
    source: &str,
) -> Result<OptiActionResult, String> {
    let source = normalize_xefg_source(Some(source));
    if let Some(old) = read_manifest(install_dir) {
        return profiles::addon(
            install_dir,
            &old,
            archive_path,
            version_label,
            false,
            source,
        );
    }
    let staging = cache::unpack(
        cache::base(),
        archive_path,
        if source == XEFG_SOURCE_VALARCK {
            "xefg-vlck"
        } else {
            "xefg"
        },
    )?;

    let valarck_root = if source == XEFG_SOURCE_VALARCK {
        let direct = staging.path().join("custom/dlssg-to-xefg-vlck");
        if direct.is_dir() {
            Some(direct)
        } else {
            WalkDir::new(staging.path())
                .max_depth(5)
                .into_iter()
                .flatten()
                .find(|entry| {
                    entry.file_type().is_dir()
                        && entry
                            .file_name()
                            .to_string_lossy()
                            .eq_ignore_ascii_case("dlssg-to-xefg-vlck")
                })
                .map(|entry| entry.into_path())
        }
    } else {
        None
    };

    if let Some(valarck_root) = valarck_root {
        let dest_rel = Path::new(XEFG_VALARCK_DIR);
        let mut tx = DirTransaction::begin(install_dir)?;
        let result = (|| -> Result<Vec<String>, String> {
            let mut installed_names = Vec::new();
            for entry in WalkDir::new(&valarck_root).follow_links(false) {
                let entry = entry.map_err(|e| e.to_string())?;
                let rel = entry
                    .path()
                    .strip_prefix(&valarck_root)
                    .map_err(|e| e.to_string())?;
                if rel.as_os_str().is_empty() {
                    continue;
                }
                if !is_safe_relative_path(rel) {
                    return Err("Недопустимый путь в архиве dlssg-to-xefg".into());
                }
                if entry.file_type().is_dir() {
                    continue;
                }
                if !entry.file_type().is_file() {
                    return Err("Ссылки в архиве dlssg-to-xefg запрещены".into());
                }
                tx.copy_from(&dest_rel.join(rel), entry.path())?;
                let rel_norm = rel.to_string_lossy().replace('\\', "/");
                if rel_norm.to_ascii_lowercase().ends_with(".dll") {
                    installed_names.push(rel_norm);
                }
            }
            tx.write_bytes(
                &dest_rel.join("dlssg").join(XEFG_VERSION_FILE),
                version_label.trim().as_bytes(),
            )?;
            Ok(installed_names)
        })();
        let installed_names = match result {
            Ok(names) => {
                tx.commit()?;
                names
            }
            Err(error) => {
                let rollback = tx.rollback();
                return Err(match rollback {
                    Ok(()) => error,
                    Err(rollback_error) => {
                        format!("{error}. Откат выполнен не полностью: {rollback_error}")
                    }
                });
            }
        };
        let names_joined = if installed_names.is_empty() {
            XEFG_DLL_NAME.to_string()
        } else {
            installed_names.join(", ")
        };
        return Ok(OptiActionResult {
            success: true,
            message: format!("DLL {names_joined} ({version_label}) установлен (Valarck)"),
            logs: vec![format!(
                "Установлена папка: optiscaler\\custom\\dlssg-to-xefg-vlck\\dlssg\\{names_joined}"
            )],
        });
    }
    if source == XEFG_SOURCE_VALARCK {
        return Err("В архиве Valarck не найдена папка custom/dlssg-to-xefg-vlck".into());
    }

    let mut dll_paths: Vec<PathBuf> = Vec::new();
    let mut license_path: Option<PathBuf> = None;
    for entry in WalkDir::new(staging.path())
        .max_depth(6)
        .into_iter()
        .flatten()
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("dll"))
        {
            dll_paths.push(path.to_path_buf());
        } else if name.eq_ignore_ascii_case("LICENSE") || name.eq_ignore_ascii_case("LICENSE.txt") {
            license_path = Some(path.to_path_buf());
        }
    }
    if dll_paths.is_empty() {
        return Err("В архиве dlssg-to-xefg не найден файл DLL".into());
    }

    let custom_rel = Path::new(XEFG_FAKEMICHAU_DIR);
    let mut tx = DirTransaction::begin(install_dir)?;
    let result = (|| -> Result<Vec<String>, String> {
        let mut installed_names = Vec::new();
        for src in &dll_paths {
            let Some(name) = src.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            tx.copy_from(&custom_rel.join(name), src)?;
            installed_names.push(name.to_string());
        }
        if let Some(lic) = license_path {
            tx.copy_from(&custom_rel.join("LICENSE"), &lic)?;
        }
        tx.write_bytes(
            &custom_rel.join(XEFG_VERSION_FILE),
            version_label.trim().as_bytes(),
        )?;
        Ok(installed_names)
    })();
    let installed_names = match result {
        Ok(names) => {
            tx.commit()?;
            names
        }
        Err(error) => {
            let rollback = tx.rollback();
            return Err(match rollback {
                Ok(()) => error,
                Err(rollback_error) => {
                    format!("{error}. Откат выполнен не полностью: {rollback_error}")
                }
            });
        }
    };

    let names_joined = installed_names.join(", ");
    Ok(OptiActionResult {
        success: true,
        message: format!("DLL {names_joined} ({version_label}) установлен"),
        logs: vec![format!(
            "Установлена папка: optiscaler\\custom\\FakeMichau\\dlssg\\{names_joined}"
        )],
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn install_xefg_impl(
    base_dir: &Path,
    exe_path: &str,
    version: Option<String>,
    asset_name_opt: Option<String>,
    download_url_opt: Option<String>,
    source: Option<&str>,
    digest: Option<&str>,
    app: Option<&AppHandle>,
) -> Result<OptiActionResult, String> {
    let _token = begin_install();
    unity::reject_single(Path::new(exe_path.trim()))?;
    let path = PathBuf::from(exe_path.trim());
    crate::safe_path::validate_absolute(&path)?;
    let install_dir = if path.is_file() {
        path.parent()
            .ok_or("Не удалось определить папку установки")?
            .to_path_buf()
    } else if path.is_dir() {
        path
    } else {
        return Err("Указанный путь игры не найден".into());
    };
    let source = normalize_xefg_source(source);

    crate::jobs::run(
        &[install_dir.clone(), base_dir.to_path_buf()],
        "Установка dlssg-to-xefg",
        || -> Result<OptiActionResult, String> {
            let xefg_cache = xefg_cache_dir(base_dir, source);
            fs::create_dir_all(&xefg_cache)
                .map_err(|e| format!("Не удалось создать папку кэша dlssg-to-xefg: {e}"))?;

            let (tag, asset_name, url, meta) = match (asset_name_opt, download_url_opt) {
                (Some(an), Some(u)) if !an.trim().is_empty() && is_allowed_download_url(&u) => {
                    let tag = version
                        .filter(|v| !v.trim().is_empty())
                        .unwrap_or_else(|| an.clone());
                    if let Some((repo, _, _)) = parse_release_url(&u) {
                        if repo != xefg_repo(source) {
                            return Err(
                                "Ссылка релиза не соответствует выбранному источнику XeFG".into()
                            );
                        }
                    }
                    let cached_zip = xefg_cache.join(sanitize_filename(&an));
                    let meta = resolve_asset_meta_cached(&u, &an, digest, &cached_zip, base_dir)?;
                    (tag, an, u, meta)
                }
                _ => {
                    emit_progress(
                        app,
                        "download",
                        "Поиск последнего релиза dlssg-to-xefg…",
                        0,
                        0,
                        0.0,
                    );
                    match fetch_latest_xefg_asset(source) {
                        Ok(res) => res,
                        Err(err) => {
                            if let Some(local_zip) = find_verified_cached_xefg(&xefg_cache) {
                                return install_xefg_from_archive(
                                    &install_dir,
                                    &local_zip,
                                    "(кэш)",
                                    source,
                                );
                            }
                            return Err(err);
                        }
                    }
                }
            };

            let cached_zip = xefg_cache.join(sanitize_filename(&asset_name));
            ensure_archive_cached(&url, &cached_zip, app, &asset_name, &meta)?;
            emit_progress(
                app,
                "install",
                format!("Установка {XEFG_DLL_NAME} ({tag})…"),
                0,
                0,
                0.0,
            );
            install_xefg_from_archive(&install_dir, &cached_zip, &tag, source)
        },
    )?
}

pub(crate) fn uninstall_fg_modules_impl(exe_path: &str) -> Result<OptiActionResult, String> {
    let path = PathBuf::from(exe_path.trim());
    crate::safe_path::validate_absolute(&path)?;
    let install_dir = if path.is_file() {
        path.parent()
            .ok_or("Не удалось определить папку установки")?
            .to_path_buf()
    } else if path.is_dir() {
        path
    } else {
        return Err("Указанный путь игры не найден".into());
    };

    crate::jobs::run(
        std::slice::from_ref(&install_dir),
        "Удаление модулей FG",
        || {
            let mfg_res = uninstall_mfg_unlocker_impl(exe_path)?;
            let mut logs = mfg_res.logs;
            let mut tx = DirTransaction::begin(&install_dir)?;
            let root_xefg = install_dir.join(XEFG_DLL_NAME);
            if root_xefg.is_file() {
                tx.remove_file(Path::new(XEFG_DLL_NAME))?;
                logs.push(format!("Удалён файл {XEFG_DLL_NAME}"));
            }
            let custom_variants = [
                PathBuf::from(XEFG_VALARCK_DIR),
                PathBuf::from("optiscaler/custom/FakeMichau/dlssg"),
                PathBuf::from("optiscaler/custom/dlssg-to-xefg/dlssg"),
                PathBuf::from("optiscaler/custom/fake/michau/dlssg"),
            ];
            for rel in &custom_variants {
                let abs = install_dir.join(rel);
                if abs.is_dir() {
                    tx.remove_tree_files(rel)?;
                    logs.push(format!("Удалена папка {}", display_path(&abs)));
                }
            }
            for rel in [
                "optiscaler/custom/dlssg-to-xefg-vlck",
                "optiscaler/custom/FakeMichau",
                "optiscaler/custom/dlssg-to-xefg",
                "optiscaler/custom/fake/michau",
                "optiscaler/custom/fake",
                "optiscaler/custom",
            ] {
                tx.schedule_cleanup_dir(Path::new(rel));
            }
            if let Some(mut manifest) = read_manifest(&install_dir) {
                manifest.installed_files.retain(|f| {
                    let lower = f.replace('\\', "/").to_ascii_lowercase();
                    lower != XEFG_DLL_NAME
                        && !lower.starts_with("optiscaler/custom/dlssg-to-xefg-vlck")
                        && !lower.starts_with("optiscaler/custom/fakemichau/dlssg")
                        && !lower.starts_with("optiscaler/custom/dlssg-to-xefg")
                        && !lower.starts_with("optiscaler/custom/fake/michau/dlssg")
                });
                let manifest_bytes = serde_json::to_vec_pretty(&manifest)
                    .map_err(|e| format!("Не удалось сериализовать манифест: {e}"))?;
                tx.write_bytes(Path::new(MANIFEST_FILE), &manifest_bytes)?;
            }
            tx.commit()?;

            Ok(OptiActionResult {
                success: true,
                message: "Модули FG удалены".into(),
                logs,
            })
        },
    )?
}

fn cache_info_impl(base_dir: &Path) -> OptiCacheInfo {
    let root = base_dir.join("optiscaler");
    if !root.is_dir() {
        return OptiCacheInfo {
            size_bytes: 0,
            file_count: 0,
        };
    }
    let mut size_bytes = 0u64;
    let mut file_count = 0usize;
    for entry in WalkDir::new(&root)
        .into_iter()
        .filter_entry(|e| e.file_name() != "scene-ini-backups")
        .flatten()
    {
        if entry.file_type().is_file() {
            file_count += 1;
            size_bytes = size_bytes.saturating_add(entry.metadata().map(|m| m.len()).unwrap_or(0));
        }
    }
    OptiCacheInfo {
        size_bytes,
        file_count,
    }
}

fn clear_cache_impl(base_dir: &Path) -> Result<OptiCacheInfo, String> {
    let root = base_dir.join("optiscaler");
    if root.is_dir() {
        // Не удаляем резервные копии пользовательских OptiScaler.ini от миграции Scene Feed
        for entry in fs::read_dir(&root)
            .map_err(|e| format!("Не удалось открыть папку кэша OptiScaler: {e}"))?
            .flatten()
        {
            if entry.file_name() == "scene-ini-backups" {
                continue;
            }
            let path = entry.path();
            if path.is_dir() {
                fs::remove_dir_all(&path)
                    .map_err(|e| format!("Не удалось очистить кэш OptiScaler: {e}"))?;
            } else {
                fs::remove_file(&path)
                    .map_err(|e| format!("Не удалось очистить кэш OptiScaler: {e}"))?;
            }
        }
    }
    Ok(cache_info_impl(base_dir))
}

#[tauri::command]
pub(crate) async fn optiscaler_xefg_releases(
    app: AppHandle,
    refresh: bool,
    source: Option<String>,
) -> Result<OptiReleasesResponse, String> {
    let base_dir = app
        .path()
        .app_local_data_dir()
        .map_err(|e| format!("Не удалось определить папку данных приложения: {e}"))?;
    tauri::async_runtime::spawn_blocking(move || {
        load_xefg_releases_impl(&base_dir, refresh, source.as_deref())
    })
    .await
    .map_err(|e| format!("Ошибка фоновой задачи: {e}"))
}

#[tauri::command]
pub(crate) async fn optiscaler_install_xefg(
    app: AppHandle,
    exe_path: String,
    version: Option<String>,
    asset_name: Option<String>,
    download_url: Option<String>,
    source: Option<String>,
    digest: Option<String>,
) -> Result<OptiActionResult, String> {
    let base_dir = app
        .path()
        .app_local_data_dir()
        .map_err(|e| format!("Не удалось определить папку данных приложения: {e}"))?;
    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        install_xefg_impl(
            &base_dir,
            &exe_path,
            version,
            asset_name,
            download_url,
            source.as_deref(),
            digest.as_deref(),
            Some(&app_handle),
        )
    })
    .await
    .map_err(|e| format!("Ошибка фоновой задачи: {e}"))?
}

#[tauri::command]
pub(crate) async fn optiscaler_uninstall_fg_modules(
    exe_path: String,
) -> Result<OptiActionResult, String> {
    tauri::async_runtime::spawn_blocking(move || uninstall_fg_modules_impl(&exe_path))
        .await
        .map_err(|e| format!("Ошибка фоновой задачи: {e}"))?
}

#[tauri::command]
pub(crate) async fn optiscaler_cache_info(app: AppHandle) -> Result<OptiCacheInfo, String> {
    let base_dir = app
        .path()
        .app_local_data_dir()
        .map_err(|e| format!("Не удалось определить папку данных приложения: {e}"))?;
    tauri::async_runtime::spawn_blocking(move || cache_info_impl(&base_dir))
        .await
        .map_err(|e| format!("Ошибка фоновой задачи: {e}"))
}

#[tauri::command]
pub(crate) async fn optiscaler_clear_cache(app: AppHandle) -> Result<OptiCacheInfo, String> {
    let base_dir = app
        .path()
        .app_local_data_dir()
        .map_err(|e| format!("Не удалось определить папку данных приложения: {e}"))?;
    tauri::async_runtime::spawn_blocking(move || clear_cache_impl(&base_dir))
        .await
        .map_err(|e| format!("Ошибка фоновой задачи: {e}"))?
}

#[tauri::command]
pub(crate) async fn optiscaler_pick_archive(
    window: WebviewWindow,
) -> Result<Option<String>, String> {
    #[cfg(windows)]
    let owner = window.hwnd().map_err(|error| error.to_string())?.0 as isize;
    #[cfg(not(windows))]
    let _ = window;
    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(windows)]
        {
            crate::native_dialog::pick_file(
                "Выберите архив OptiScaler (.7z / .zip)",
                &["7z", "zip"],
                owner,
            )
        }
        #[cfg(not(windows))]
        {
            Ok(crate::native_dialog::pick_file(
                "Выберите архив OptiScaler (.7z / .zip)",
                &["7z", "zip"],
            ))
        }
    })
    .await
    .map_err(|error| format!("Диалог выбора прерван: {error}"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::write::SimpleFileOptions;

    fn make_test_zip(path: &Path, dll_bytes: &[u8], ini_text: &str) {
        let file = fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = SimpleFileOptions::default();
        zip.start_file("OptiScaler.dll", opts).unwrap();
        zip.write_all(dll_bytes).unwrap();
        zip.start_file("OptiScaler.ini", opts).unwrap();
        zip.write_all(ini_text.as_bytes()).unwrap();
        zip.start_file("libxess.dll", opts).unwrap();
        zip.write_all(b"xess-runtime").unwrap();
        zip.start_file("setup_windows.bat", opts).unwrap();
        zip.write_all(b"@echo off").unwrap();
        zip.finish().unwrap();
    }

    #[test]
    fn validates_proxy_names_and_download_urls() {
        assert_eq!(validate_proxy_name("DXGI.DLL").unwrap(), "dxgi.dll");
        assert_eq!(validate_proxy_name("winmm.dll").unwrap(), "winmm.dll");
        assert!(validate_proxy_name("kernel32.dll").is_err());
        assert!(validate_proxy_name("../dxgi.dll").is_err());

        assert!(is_allowed_download_url(
            "https://github.com/optiscaler/OptiScaler/releases/download/v0.7.7/OptiScaler_0.7.7.7z"
        ));
        assert!(!is_allowed_download_url(
            "http://github.com/optiscaler/OptiScaler/file.7z"
        ));
        assert!(!is_allowed_download_url(
            "https://evil.example/OptiScaler.7z"
        ));
    }

    #[test]
    fn ini_patcher_preserves_comments_and_updates_values() {
        let input = "; User comment\n[Upscalers]\nDx12Upscaler=auto\nCustomFlag=123\n\n[Menu]\nOverlayMenu=true\nShortcutKey=0x2D\n";
        let cfg = OptiConfig {
            gpu_preset: "auto".into(),
            upscaler: "auto".into(),
            spoofing: "true".into(),
            shortcut_key: "0x24".into(),
            overlay_menu: true,
            show_fps: true,
            fg_enabled: "true".into(),
            fg_input: "upscaler".into(),
            fg_output: "fsrfg".into(),
            fg_nvgx: "Nukems".into(),
            load_asi_plugins: false,
            log_to_file: true,
        };
        let patched = patch_optiscaler_ini(input, &cfg);
        assert!(patched.contains("; User comment"));
        assert!(patched.contains("CustomFlag=123"));
        assert!(patched.contains("Dx12Upscaler=auto"));
        assert!(patched.contains("ShortcutKey=0x24"));
        assert!(patched.contains("ShowFps=true"));
        assert!(patched.contains("[Spoofing]"));
        assert!(patched.contains("Dxgi=true"));
        assert!(patched.contains("[FrameGen]"));
        assert!(patched.contains("Enabled=true"));
        assert!(patched.contains("FGInput=upscaler"));
        assert!(patched.contains("FGOutput=fsrfg"));
        assert!(patched.contains("FGNvngxReplacement=Nukems"));
        assert!(patched.contains("[Log]"));
        assert!(patched.contains("LogToFile=true"));

        let parsed = parse_optiscaler_ini(&patched);
        assert_eq!(parsed.upscaler, "auto");
        assert_eq!(parsed.spoofing, "true");
        assert_eq!(parsed.shortcut_key, "0x24");
        assert!(parsed.show_fps);
        assert!(parsed.log_to_file);
        assert_eq!(parsed.fg_enabled, "true");
        assert_eq!(parsed.fg_input, "upscaler");
        assert_eq!(parsed.fg_output, "fsrfg");
        assert_eq!(parsed.fg_nvgx, "Nukems");

        // Нормализация регистра hex, десятичного кода и имени клавиши
        assert_eq!(normalize_shortcut_key("0x2d"), "0x2D");
        assert_eq!(normalize_shortcut_key("45"), "0x2D");
        assert_eq!(normalize_shortcut_key("Insert"), "0x2D");
        assert_eq!(normalize_shortcut_key("0x7a"), "0x7A");
        let lower_ini = parse_optiscaler_ini("[Menu]\nShortcutKey=0x2d\n");
        assert_eq!(lower_ini.shortcut_key, "0x2D");
    }

    #[test]
    fn install_switch_proxy_and_uninstall_restore_original_dll() {
        let temp = tempfile::tempdir().unwrap();
        let game_dir = temp.path().join("MyGame");
        let bin_dir = game_dir.join("Game").join("Binaries").join("Win64");
        let engine_bin = game_dir.join("Engine").join("Binaries").join("Win64");
        fs::create_dir_all(&bin_dir).unwrap();
        fs::create_dir_all(&engine_bin).unwrap();
        let exe_path = bin_dir.join("MyGame-Win64-Shipping.exe");
        fs::write(&exe_path, vec![0u8; 4096]).unwrap();
        fs::write(game_dir.join("MyGame.exe"), vec![0u8; 1024]).unwrap();
        fs::write(engine_bin.join("EpicWebHelper.exe"), vec![0u8; 1024]).unwrap();
        fs::write(bin_dir.join("dxgi.dll"), b"original-reshade-dll").unwrap();
        fs::write(bin_dir.join("nvngx_dlss.dll"), b"dlss-stub").unwrap();
        fs::write(bin_dir.join("amd_fidelityfx_dx12.dll"), b"fsr-stub").unwrap();

        let archive_path = temp.path().join("OptiScaler_0.7.7.zip");
        make_test_zip(&archive_path, b"optiscaler-v077", DEFAULT_OPTISCALER_INI);

        // Предварительно создаём локальный кэш streamline и libxess_fg, чтобы тест проверял копирование и удаление в офлайне
        let cached_sl = temp.path().join("optiscaler").join("streamline");
        fs::create_dir_all(&cached_sl).unwrap();
        fs::write(cached_sl.join("sl.interposer.dll"), b"sl-interposer").unwrap();
        fs::write(cached_sl.join("nvngx_dlss.dll"), b"sl-dlss").unwrap();
        let cached_xefg = temp.path().join("optiscaler").join("libxess_fg");
        fs::create_dir_all(&cached_xefg).unwrap();
        fs::write(cached_xefg.join("libxess_fg.dll"), b"custom-libxess-fg").unwrap();

        let inspected = inspect_game_impl(&game_dir.to_string_lossy()).unwrap();
        assert_eq!(inspected.engine, "Unreal Engine");
        assert_eq!(inspected.exes.len(), 1);
        assert_eq!(
            inspected.selected_exe.as_deref(),
            Some(display_path(&exe_path).as_str())
        );
        assert_eq!(
            inspected.detected_upscalers,
            vec!["DLSS".to_string(), "FSR".to_string()]
        );
        assert!(!inspected.installed);
        assert!(inspected.exes[0]
            .existing_proxies
            .contains(&"dxgi.dll".to_string()));

        // Устанавливаем как dxgi.dll с резервным копированием существующего dxgi.dll
        let res = install_optiscaler_impl(
            temp.path(),
            &OptiInstallRequest {
                exe_path: exe_path.to_string_lossy().into(),
                channel: "local".into(),
                version: "v0.7.7".into(),
                asset_name: None,
                download_url: None,
                local_archive_path: Some(archive_path.to_string_lossy().into()),
                proxy_dll: "dxgi.dll".into(),
                digest: None,
                unity_bridge_version: None,
                unity_mfg_version: None,
                unity_xefg_version: None,
                config: OptiConfig {
                    spoofing: "true".into(),
                    shortcut_key: "0x24".into(),
                    overlay_menu: true,
                    show_fps: true,
                    ..OptiConfig::default()
                },
            },
            None,
        )
        .unwrap();
        assert!(res.success);
        assert_eq!(
            fs::read(bin_dir.join("dxgi.dll")).unwrap(),
            b"optiscaler-v077"
        );
        assert!(bin_dir.join("libxess.dll").is_file());
        assert!(bin_dir
            .join("optiscaler")
            .join("streamline")
            .join("sl.interposer.dll")
            .is_file());
        assert_eq!(
            fs::read(bin_dir.join("optiscaler").join("libxess_fg.dll")).unwrap(),
            b"custom-libxess-fg"
        );
        assert!(temp
            .path()
            .join("optiscaler")
            .join("streamline")
            .join("sl.interposer.dll")
            .is_file());
        assert!(bin_dir
            .join("optiscaler")
            .join("plugins")
            .join("OptiPatcher.asi")
            .is_file());
        assert!(fs::read_to_string(bin_dir.join(INI_FILE))
            .unwrap()
            .contains("LoadAsiPlugins=true"));
        let post_install = inspect_game_impl(&game_dir.to_string_lossy()).unwrap();
        assert!(!post_install.fg_plugins_installed);
        assert!(!post_install.mfg_unlocker_installed);
        assert!(!bin_dir.join("setup_windows.bat").exists());

        // Переключаем proxy на winmm.dll — оригинальный dxgi.dll должен восстановиться
        let res2 = install_optiscaler_impl(
            temp.path(),
            &OptiInstallRequest {
                exe_path: exe_path.to_string_lossy().into(),
                channel: "local".into(),
                version: "v0.7.7".into(),
                asset_name: None,
                download_url: None,
                local_archive_path: Some(archive_path.to_string_lossy().into()),
                proxy_dll: "winmm.dll".into(),
                digest: None,
                unity_bridge_version: None,
                unity_mfg_version: None,
                unity_xefg_version: None,
                config: OptiConfig::default(),
            },
            None,
        )
        .unwrap();
        assert!(res2.success);
        assert_eq!(
            fs::read(bin_dir.join("dxgi.dll")).unwrap(),
            b"original-reshade-dll"
        );
        assert_eq!(
            fs::read(bin_dir.join("winmm.dll")).unwrap(),
            b"optiscaler-v077"
        );

        // Удаление убирает winmm.dll, libxess.dll, OptiScaler.ini и манифест
        let unres = uninstall_optiscaler_impl(&exe_path.to_string_lossy()).unwrap();
        assert!(unres.success);
        assert!(!bin_dir.join("winmm.dll").exists());
        assert!(!bin_dir.join("libxess.dll").exists());
        assert!(!bin_dir
            .join("optiscaler")
            .join("streamline")
            .join("sl.interposer.dll")
            .exists());
        assert!(!bin_dir.join("optiscaler").join("libxess_fg.dll").exists());
        assert!(!bin_dir.join("optiscaler").exists());
        assert!(!bin_dir.join(INI_FILE).exists());
        assert!(!bin_dir.join(MANIFEST_FILE).exists());
        assert_eq!(
            fs::read(bin_dir.join("dxgi.dll")).unwrap(),
            b"original-reshade-dll"
        );
    }

    #[test]
    fn mfg_unlocker_renames_dll_to_asi_and_enables_load_asi_plugins() {
        let temp = tempfile::tempdir().unwrap();
        let game_dir = temp.path().join("MfgGame");
        fs::create_dir_all(&game_dir).unwrap();
        let exe_path = game_dir.join("Game.exe");
        fs::write(&exe_path, vec![0u8; 2048]).unwrap();
        fs::write(
            game_dir.join(INI_FILE),
            "[Plugins]\r\nLoadAsiPlugins=auto\r\n",
        )
        .unwrap();

        let zip_path = temp.path().join("MFGUnlocker-v1.7.3.zip");
        {
            let file = fs::File::create(&zip_path).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            zip.start_file("MFGUnlocker.dll", SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"mfg-unlocker-binary").unwrap();
            zip.finish().unwrap();
        }

        let res = install_mfg_unlocker_from_archive(&game_dir, &zip_path, "v1.7.3").unwrap();
        assert!(res.success);
        let asi = game_dir
            .join("optiscaler")
            .join("plugins")
            .join("MFGUnlocker.asi");
        assert_eq!(fs::read(&asi).unwrap(), b"mfg-unlocker-binary");
        let ini = fs::read_to_string(game_dir.join(INI_FILE)).unwrap();
        assert!(ini.contains("LoadAsiPlugins=true"));

        let inspected = inspect_game_impl(&game_dir.to_string_lossy()).unwrap();
        assert!(inspected.mfg_unlocker_installed);
        assert_eq!(inspected.mfg_unlocker_version.as_deref(), Some("v1.7.3"));
        assert!(inspected.fg_plugins_installed);
        assert!(inspected.config.load_asi_plugins);

        let unres = uninstall_mfg_unlocker_impl(&exe_path.to_string_lossy()).unwrap();
        assert!(unres.success);
        assert!(!asi.exists());
        assert!(!game_dir
            .join("optiscaler")
            .join("plugins")
            .join(".mfg-unlocker-version")
            .exists());
        let ini_after = fs::read_to_string(game_dir.join(INI_FILE)).unwrap();
        assert!(ini_after.contains("LoadAsiPlugins=auto"));
    }

    #[test]
    fn detects_unmanaged_proxy_dll_and_fakemichau_xefg_layout() {
        let temp = tempfile::tempdir().unwrap();
        let game_dir = temp.path().join("ManualOptiGame");
        let xefg_dir = game_dir
            .join("optiscaler")
            .join("custom")
            .join("FakeMichau")
            .join("dlssg");
        fs::create_dir_all(&xefg_dir).unwrap();
        fs::write(game_dir.join("Game.exe"), vec![0u8; 4096]).unwrap();

        // Имитируем ручную установку OptiScaler без .cgs-optiscaler.json и .ini
        let mut fake_dll = vec![0u8; 32 * 1024];
        fake_dll[100..110].copy_from_slice(b"OptiScaler");
        fs::write(game_dir.join("winmm.dll"), &fake_dll).unwrap();

        // Имитируем dlssg-to-xefg, установленный оригиналом в optiscaler\custom\FakeMichau\dlssg
        fs::write(xefg_dir.join(XEFG_DLL_NAME), b"xefg-dll").unwrap();
        fs::write(xefg_dir.join(XEFG_VERSION_FILE), b"build-17").unwrap();

        let inspected = inspect_game_impl(&game_dir.to_string_lossy()).unwrap();
        assert!(inspected.installed);
        assert_eq!(inspected.installed_proxy.as_deref(), Some("winmm.dll"));
        assert!(inspected.xefg_installed);
        assert_eq!(inspected.xefg_version.as_deref(), Some("build-17"));
        assert!(inspected.fg_plugins_installed);
    }

    #[test]
    fn deep_upscaler_detection_finds_static_exe_and_blocks_none() {
        let temp = tempfile::tempdir().unwrap();

        // 1. Игра без апскейлеров (папка optiscaler/ не должна учитываться)
        let plain = temp.path().join("PlainGame");
        fs::create_dir_all(plain.join("optiscaler")).unwrap();
        let plain_exe = plain.join("PlainGame.exe");
        fs::write(&plain_exe, b"MZ plain game binary without upscalers").unwrap();
        fs::write(plain.join("optiscaler").join("libxess.dll"), b"bundled").unwrap();
        assert!(detect_upscalers_deep(&plain, &plain_exe).is_empty());

        // 2. Статически слинкованный FSR 2 внутри .exe (без отдельной DLL)
        let static_fsr = temp.path().join("StaticFsrGame");
        fs::create_dir_all(&static_fsr).unwrap();
        let fsr_exe = static_fsr.join("FsrGame.exe");
        fs::write(&fsr_exe, b"MZ ... ffxFsr2ContextCreate ... shader").unwrap();
        assert_eq!(
            detect_upscalers_deep(&static_fsr, &fsr_exe),
            vec!["FSR".to_string()]
        );

        // 3. UE-игра с ярлыком в Binaries/Win64 и DLSS в Plugins/DLSS
        let ue_root = temp.path().join("UnrealGame");
        let ue_bin = ue_root.join("UnrealGame").join("Binaries").join("Win64");
        let ue_dlss = ue_root
            .join("UnrealGame")
            .join("Plugins")
            .join("DLSS")
            .join("Binaries")
            .join("Win64");
        fs::create_dir_all(ue_root.join("Engine")).unwrap();
        fs::create_dir_all(&ue_bin).unwrap();
        fs::create_dir_all(&ue_dlss).unwrap();
        let ue_exe = ue_bin.join("UnrealGame-Win64-Shipping.exe");
        fs::write(&ue_exe, b"MZ ue shipping binary").unwrap();
        fs::write(ue_dlss.join("nvngx_dlss.dll"), b"dlss").unwrap();
        assert_eq!(
            detect_upscalers_deep(&ue_exe, &ue_exe),
            vec!["DLSS".to_string()]
        );
    }

    #[test]
    fn unity_without_upscaler_is_visible_and_uses_matching_exe() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("Build");
        fs::create_dir_all(dir.join("Demo_Data")).unwrap();
        fs::write(dir.join("UnityPlayer.dll"), b"engine").unwrap();
        fs::write(dir.join("Demo.exe"), b"game").unwrap();
        fs::write(dir.join("UnityCrashHandler64.exe"), b"tool").unwrap();
        fs::write(tmp.path().join("Launcher.exe"), b"launcher").unwrap();
        let root = display_path(tmp.path());
        let info = inspect_game_impl(&root).unwrap();
        assert_eq!(info.engine, "Unity");
        assert_eq!(
            info.selected_exe.unwrap(),
            display_path(&dir.join("Demo.exe"))
        );
        assert!(scan_badges_impl(&[root])[0]
            .upscalers
            .contains(&"Unity".to_string()));
        assert!(unity::reject_single(&dir.join("Demo.exe")).is_err());
    }

    #[test]
    fn managed_plugin_updates_preserve_custom_files() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut m = OptiManifest {
            channel: "nightly".into(),
            version: "v1".into(),
            proxy_dll: "winmm.dll".into(),
            installed_files: vec![INI_FILE.into(), "winmm.dll".into()],
            backed_up_files: vec![],
            bridge_version: None,
            installed_at: 1,
        };
        fs::write(dir.join(INI_FILE), b"[Plugins]\nLoadAsiPlugins=true").unwrap();
        fs::write(dir.join("winmm.dll"), b"proxy").unwrap();
        write_manifest(dir, &m).unwrap();
        let personal = dir.join("optiscaler/custom/FakeMichau/dlssg/other.dll");
        fs::create_dir_all(personal.parent().unwrap()).unwrap();
        fs::write(&personal, b"third party").unwrap();
        for n in 1..=2 {
            let zip = dir.join("plugin.zip");
            let mut writer = zip::ZipWriter::new(fs::File::create(&zip).unwrap());
            writer
                .start_file("MFGUnlocker.dll", zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(&[n]).unwrap();
            writer.finish().unwrap();
            install_mfg_unlocker_from_archive(dir, &zip, &n.to_string()).unwrap();
            if n == 1 {
                fs::write(dir.join(INI_FILE), b"; personal").unwrap();
            }
            let mut writer = zip::ZipWriter::new(fs::File::create(&zip).unwrap());
            writer
                .start_file(
                    format!("xefg{n}.dll"),
                    zip::write::SimpleFileOptions::default(),
                )
                .unwrap();
            writer.write_all(&[n]).unwrap();
            writer.finish().unwrap();
            install_xefg_from_archive(dir, &zip, &n.to_string(), "fakemichau").unwrap();
        }
        m = read_manifest(dir).unwrap();
        assert_eq!(fs::read(dir.join(INI_FILE)).unwrap(), b"; personal");
        assert_eq!(
            fs::read(dir.join("optiscaler/plugins/MFGUnlocker.asi")).unwrap(),
            [2]
        );
        assert_eq!(fs::read(&personal).unwrap(), b"third party");
        assert!(!personal.with_file_name("xefg1.dll").exists());
        assert_eq!(fs::read(personal.with_file_name("xefg2.dll")).unwrap(), [2]);
        assert!(m.installed_files.iter().all(|rel| dir.join(rel).is_file()));
    }

    #[test]
    fn selects_valarck_xefg_asset_and_ignores_extra_files() {
        let assets = vec![
            GitHubAsset {
                name: "dlssg-to-xefg-30-vlck-v20.zip.sha256".into(),
                browser_download_url: "https://github.com/Valarck82/xefg-FakeMichau-tuned-by-Valarck/releases/download/build-30+vlck-v20/dlssg-to-xefg-30-vlck-v20.zip.sha256".into(),
                size: 64,
                digest: None,
            },
            GitHubAsset {
                name: "source.zip".into(),
                browser_download_url: "https://github.com/Valarck82/xefg-FakeMichau-tuned-by-Valarck/releases/download/build-30+vlck-v20/source.zip".into(),
                size: 1024,
                digest: Some(format!("sha256:{}", "a".repeat(64))),
            },
            GitHubAsset {
                name: "dlssg-to-xefg-30-vlck-v20.zip".into(),
                browser_download_url: "https://github.com/Valarck82/xefg-FakeMichau-tuned-by-Valarck/releases/download/build-30+vlck-v20/dlssg-to-xefg-30-vlck-v20.zip".into(),
                size: 2048,
                digest: Some(format!("sha256:{}", "b".repeat(64))),
            },
        ];
        let picked = pick_xefg_asset(&assets, "valarck").unwrap();
        assert_eq!(picked.name, "dlssg-to-xefg-30-vlck-v20.zip");
        let picked_default = pick_xefg_asset(&assets, "fakemichau").unwrap();
        assert_eq!(picked_default.name, "dlssg-to-xefg-30-vlck-v20.zip");
    }

    #[test]
    fn installs_detects_and_removes_valarck_xefg_layout() {
        let temp = tempfile::tempdir().unwrap();
        let game_dir = temp.path().join("ValarckGame");
        fs::create_dir_all(&game_dir).unwrap();
        let exe = game_dir.join("Game.exe");
        fs::write(&exe, b"MZ").unwrap();
        let zip_path = temp.path().join("dlssg-to-xefg-30-vlck-v20.zip");
        {
            let file = fs::File::create(&zip_path).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            let opts = SimpleFileOptions::default();
            zip.start_file(
                "custom/dlssg-to-xefg-vlck/dlssg/dlssg_to_xefg_intel_is_better.dll",
                opts,
            )
            .unwrap();
            zip.write_all(b"valarck-dll").unwrap();
            zip.start_file("custom/dlssg-to-xefg-vlck/LICENSE", opts)
                .unwrap();
            zip.write_all(b"MIT").unwrap();
            zip.finish().unwrap();
        }
        let res = install_xefg_from_archive(&game_dir, &zip_path, "build-30+vlck-v20", "valarck")
            .unwrap();
        assert!(res.success);
        let dll = game_dir
            .join("optiscaler/custom/dlssg-to-xefg-vlck/dlssg/dlssg_to_xefg_intel_is_better.dll");
        assert_eq!(fs::read(&dll).unwrap(), b"valarck-dll");
        assert!(game_dir
            .join("optiscaler/custom/dlssg-to-xefg-vlck/LICENSE")
            .is_file());
        let (installed, version, variant) = detect_xefg_status(&game_dir);
        assert!(installed);
        assert_eq!(version.as_deref(), Some("build-30+vlck-v20"));
        assert_eq!(variant.as_deref(), Some("valarck"));
        let inspected = inspect_game_impl(&game_dir.to_string_lossy()).unwrap();
        assert!(inspected.xefg_installed);
        assert_eq!(inspected.xefg_variant.as_deref(), Some("valarck"));

        let unres = uninstall_fg_modules_impl(&exe.to_string_lossy()).unwrap();
        assert!(unres.success);
        assert!(!game_dir
            .join("optiscaler/custom/dlssg-to-xefg-vlck")
            .exists());
        assert!(!detect_xefg_status(&game_dir).0);
    }

    #[test]
    fn detects_both_xefg_variants_and_prefers_valarck() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let fake = dir.join("optiscaler/custom/FakeMichau/dlssg");
        let vlck = dir.join("optiscaler/custom/dlssg-to-xefg-vlck/dlssg");
        fs::create_dir_all(&fake).unwrap();
        fs::create_dir_all(&vlck).unwrap();
        fs::write(fake.join(XEFG_DLL_NAME), b"fake").unwrap();
        fs::write(fake.join(XEFG_VERSION_FILE), b"build-30").unwrap();
        fs::write(vlck.join(XEFG_DLL_NAME), b"vlck").unwrap();
        fs::write(vlck.join(XEFG_VERSION_FILE), b"build-30+vlck-v20").unwrap();
        let (installed, version, variant) = detect_xefg_status(dir);
        assert!(installed);
        assert_eq!(variant.as_deref(), Some("valarck"));
        assert_eq!(version.as_deref(), Some("build-30+vlck-v20"));
    }

    #[test]
    fn parses_unity_component_versions_in_install_request() {
        let value = serde_json::json!({
            "exePath": "C:\\Game\\Game.exe",
            "channel": "nightly",
            "version": "nightly-1",
            "proxyDll": "dxgi.dll",
            "unityBridgeVersion": "v1.2.3+build",
            "unityMfgVersion": "v1.7.3",
            "unityXefgVersion": "build-30"
        });
        let req: OptiInstallRequest = serde_json::from_value(value).unwrap();
        assert_eq!(req.unity_bridge_version.as_deref(), Some("v1.2.3+build"));
        assert_eq!(req.unity_mfg_version.as_deref(), Some("v1.7.3"));
        assert_eq!(req.unity_xefg_version.as_deref(), Some("build-30"));
        assert!(req.digest.is_none());
        let minimal: OptiInstallRequest = serde_json::from_value(serde_json::json!({
            "exePath": "C:\\Game\\Game.exe",
            "channel": "stable",
            "version": "v1",
            "proxyDll": "dxgi.dll"
        }))
        .unwrap();
        assert!(minimal.unity_bridge_version.is_none());
        assert!(minimal.unity_mfg_version.is_none());
        assert!(minimal.unity_xefg_version.is_none());
    }

    #[test]
    fn bridge_release_asset_filter_and_cache() {
        let assets = vec![
            GitHubAsset {
                name: "UnityUpscalerBridge-1.2.3.zip.sha256".into(),
                browser_download_url: "https://github.com/cdozdil/UnityUpscalerBridge/releases/download/v1.2.3/UnityUpscalerBridge-1.2.3.zip.sha256".into(),
                size: 64,
                digest: None,
            },
            GitHubAsset {
                name: "UnityUpscalerBridge-1.2.3-source.zip".into(),
                browser_download_url: "https://github.com/cdozdil/UnityUpscalerBridge/releases/download/v1.2.3/UnityUpscalerBridge-1.2.3-source.zip".into(),
                size: 100,
                digest: Some(format!("sha256:{}", "a".repeat(64))),
            },
            GitHubAsset {
                name: "UnityUpscalerBridge-1.2.3.zip".into(),
                browser_download_url: "https://github.com/cdozdil/UnityUpscalerBridge/releases/download/v1.2.3/UnityUpscalerBridge-1.2.3.zip".into(),
                size: 2048,
                digest: Some(format!("sha256:{}", "b".repeat(64))),
            },
        ];
        let picked = pick_bridge_asset(&assets).unwrap();
        assert_eq!(picked.name, "UnityUpscalerBridge-1.2.3.zip");

        let temp = tempfile::tempdir().unwrap();
        let digest = "b".repeat(64);
        let archive = temp.path().join("optiscaler/archives/unity").join(&digest);
        fs::create_dir_all(archive.parent().unwrap()).unwrap();
        fs::write(&archive, b"cached").unwrap();
        let release = OptiRelease {
            tag: "v1.2.3".into(),
            name: "v1.2.3".into(),
            channel: "bridge".into(),
            published_at: String::new(),
            prerelease: false,
            asset_name: "UnityUpscalerBridge-1.2.3.zip".into(),
            download_url: "https://github.com/cdozdil/UnityUpscalerBridge/releases/download/v1.2.3/UnityUpscalerBridge-1.2.3.zip".into(),
            size: 2048,
            cached: false,
            digest: Some(format!("sha256:{digest}")),
        };
        let cache_path = bridge_releases_cache_path(temp.path());
        fs::create_dir_all(cache_path.parent().unwrap()).unwrap();
        fs::write(&cache_path, serde_json::to_vec(&vec![release]).unwrap()).unwrap();
        let (releases, fresh) = load_cached_bridge_releases(temp.path()).unwrap();
        assert!(fresh);
        assert_eq!(releases.len(), 1);
        assert!(releases[0].cached);
        assert_eq!(releases[0].channel, "bridge");
    }

    #[test]
    fn clear_cache_preserves_scene_ini_backups() {
        let temp = tempfile::tempdir().unwrap();
        let opti_root = temp.path().join("optiscaler");
        fs::create_dir_all(opti_root.join("archives")).unwrap();
        fs::write(opti_root.join("archives").join("a.zip"), vec![b'a'; 120]).unwrap();
        let backup = opti_root.join("scene-ini-backups/saved.ini");
        fs::create_dir_all(backup.parent().unwrap()).unwrap();
        fs::write(&backup, b"personal").unwrap();

        let info = cache_info_impl(temp.path());
        assert_eq!(info.file_count, 1);
        assert_eq!(info.size_bytes, 120);

        let cleared = clear_cache_impl(temp.path()).unwrap();
        assert_eq!(fs::read(&backup).unwrap(), b"personal");
        assert_eq!(cleared.file_count, 0);
        assert_eq!(cleared.size_bytes, 0);
    }
}
