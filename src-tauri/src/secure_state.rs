//! Всё состояние WebView переносится в пользовательское хранилище DPAPI, ключи не возвращаются UI
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};
use tauri::{AppHandle, Manager};
static STATE_LOCK: Mutex<()> = Mutex::new(());
static STATE_CACHE: Mutex<Option<(PathBuf, State)>> = Mutex::new(None);
const SECRET_KEYS: &[&str] = &["hubcapKey", "ryuuKey"];
const MAX_STATE: usize = 16 * 1024 * 1024;
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct State {
    schema_version: u32,
    migrated: bool,
    values: BTreeMap<String, String>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StateView {
    values: BTreeMap<String, String>,
    secret_configured: BTreeMap<String, bool>,
    migration_verified: bool,
}
fn path(app: &AppHandle) -> Result<PathBuf, String> {
    let root = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    crate::safe_path::join(&root, "state-v1.dpapi")
}
#[cfg(windows)]
pub(crate) fn crypt(bytes: &[u8], encrypt: bool) -> Result<Vec<u8>, String> {
    use windows::{
        core::PCWSTR,
        Win32::{
            Foundation::{LocalFree, HLOCAL},
            Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB},
        },
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(bytes.len()).map_err(|_| "Слишком много данных")?,
        pbData: bytes.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // Только текущая учётная запись Windows; без CRYPTPROTECT_LOCAL_MACHINE
    unsafe {
        let result = if encrypt {
            CryptProtectData(&input, PCWSTR::null(), None, None, None, 1, &mut output)
        } else {
            CryptUnprotectData(&input, None, None, None, None, 1, &mut output)
        };
        result.map_err(|e| format!("Ошибка пользовательского хранилища Windows: {e}"))?;
        let data = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData as *mut _)));
        Ok(data)
    }
}
#[cfg(not(windows))]
pub(crate) fn crypt(_: &[u8], _: bool) -> Result<Vec<u8>, String> {
    Err("Защищённое хранилище доступно только в Windows; открытая копия не создаётся".into())
}
fn cached_state(target: &Path) -> Option<State> {
    STATE_CACHE.lock().ok().and_then(|cache| {
        cache
            .as_ref()
            .filter(|(cached_path, _)| cached_path == target)
            .map(|(_, state)| state.clone())
    })
}

fn read_state_file(target: &Path) -> Result<State, String> {
    let data = match fs::read(target) {
        Ok(data) => data,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(State {
                schema_version: 1,
                ..State::default()
            });
        }
        Err(e) => return Err(e.to_string()),
    };
    if data.len() > MAX_STATE + 64 * 1024 {
        return Err("Файл состояния слишком большой".into());
    }
    let state: State = serde_json::from_slice(&crypt(&data, false)?)
        .map_err(|_| "Хранилище состояния повреждено")?;
    if state.schema_version != 1 {
        return Err("Неизвестная версия хранилища; автоматический сброс запрещён".into());
    }
    Ok(state)
}

/// Загрузка состояния; вызывающий уже удерживает STATE_LOCK.
fn load_unlocked(app: &AppHandle) -> Result<State, String> {
    let target = path(app)?;
    if let Some(state) = cached_state(&target) {
        return Ok(state);
    }
    let state = read_state_file(&target)?;
    if let Ok(mut cache) = STATE_CACHE.lock() {
        // Не перезаписываем более свежее состояние, записанное параллельно
        if let Some((cached_path, cached_state)) = cache.as_ref() {
            if cached_path == &target {
                return Ok(cached_state.clone());
            }
        }
        *cache = Some((target, state.clone()));
    }
    Ok(state)
}

fn load(app: &AppHandle) -> Result<State, String> {
    let target = path(app)?;
    // Быстрая проверка кэша; при промахе берём STATE_LOCK, чтобы не читать файл во время записи
    if let Some(state) = cached_state(&target) {
        return Ok(state);
    }
    let _lock = STATE_LOCK.lock().map_err(|_| "Хранилище занято")?;
    load_unlocked(app)
}
fn save(app: &AppHandle, state: &State, verify_roundtrip: bool) -> Result<(), String> {
    let target = path(app)?;
    let data = serde_json::to_vec(state).map_err(|e| e.to_string())?;
    if data.len() > MAX_STATE || state.values.len() > 10_000 {
        return Err("Превышен размер состояния".into());
    }
    let encrypted = crypt(&data, true)?;
    crate::durable::write(&target, &encrypted)?;
    if verify_roundtrip && crypt(&fs::read(&target).map_err(|e| e.to_string())?, false)? != data {
        return Err("Проверка миграции после записи не пройдена".into());
    }
    if let Ok(mut cache) = STATE_CACHE.lock() {
        *cache = Some((target, state.clone()));
    }
    Ok(())
}
fn view(state: State) -> StateView {
    let secret_configured = SECRET_KEYS
        .iter()
        .map(|key| {
            (
                key.to_string(),
                state.values.get(*key).is_some_and(|v| !v.trim().is_empty()),
            )
        })
        .collect();
    let values = state
        .values
        .into_iter()
        .filter(|(key, _)| !SECRET_KEYS.contains(&key.as_str()))
        .collect();
    StateView {
        values,
        secret_configured,
        migration_verified: state.migrated,
    }
}
#[cfg(windows)]
pub(crate) fn run_as_admin_enabled(app: &AppHandle) -> Result<bool, String> {
    let state = load(app)?;
    crate::startup_policy::enabled(state.values.get("cgs-run-as-admin").map(String::as_str))
}
#[tauri::command]
pub async fn state_bootstrap(
    app: AppHandle,
    legacy: BTreeMap<String, String>,
) -> Result<StateView, String> {
    tauri::async_runtime::spawn_blocking(move || {
        // Прогреваем кэш перед повторным чтением под STATE_LOCK (при промахе load() сам берёт лок)
        let _ = load(&app)?;
        let _lock = STATE_LOCK.lock().map_err(|_| "Хранилище занято")?;
        let mut state = load_unlocked(&app)?;
        if !state.migrated {
            for (key, value) in legacy {
                state.values.entry(key).or_insert(value);
            }
            state.migrated = true;
            save(&app, &state, true)?;
        }
        Ok(view(state))
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub async fn state_apply(
    app: AppHandle,
    changes: BTreeMap<String, Option<String>>,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _ = load(&app)?;
        let _lock = STATE_LOCK.lock().map_err(|_| "Хранилище занято")?;
        let mut state = load_unlocked(&app)?;
        let mut dirty = false;
        for (key, value) in changes {
            if SECRET_KEYS.contains(&key.as_str()) {
                return Err("API-ключи изменяются отдельной командой".into());
            }
            match value {
                Some(value) => {
                    if state.values.get(&key) != Some(&value) {
                        state.values.insert(key, value);
                        dirty = true;
                    }
                }
                None => {
                    if state.values.remove(&key).is_some() {
                        dirty = true;
                    }
                }
            }
        }
        if !dirty {
            return Ok(());
        }
        save(&app, &state, false)
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub async fn state_set_secret(
    app: AppHandle,
    service: String,
    value: String,
) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let key = match service.as_str() {
            "hubcap" => "hubcapKey",
            "ryuu" => "ryuuKey",
            _ => return Err("Неизвестный сервис".into()),
        };
        if value.len() > 16_384 {
            return Err("Слишком длинный API-ключ".into());
        }
        let _ = load(&app)?;
        let _lock = STATE_LOCK.lock().map_err(|_| "Хранилище занято")?;
        let mut state = load_unlocked(&app)?;
        let configured = !value.trim().is_empty();
        if configured {
            state.values.insert(key.into(), value.trim().into());
        } else {
            state.values.remove(key);
        }
        save(&app, &state, false)?;
        Ok(configured)
    })
    .await
    .map_err(|e| e.to_string())?
}
pub fn secret(app: &AppHandle, service: &str) -> Result<String, String> {
    let key = match service {
        "hubcap" => "hubcapKey",
        "ryuu" => "ryuuKey",
        _ => return Err("Неизвестный сервис".into()),
    };
    let state = load(app)?;
    if service == "ryuu" {
        return crate::ryuu_auth::resolve_key(
            state.values.get("ryuuKeySource").map(String::as_str),
            state.values.get("ryuuKey").map(String::as_str),
        )
        .map(str::to_owned);
    }
    state
        .values
        .get(key)
        .filter(|v| !v.is_empty())
        .cloned()
        .ok_or_else(|| "Укажите API-ключ в настройках".into())
}
pub fn get(app: &AppHandle, key: &str) -> Result<Option<String>, String> {
    if SECRET_KEYS.contains(&key) {
        return Err("Секрет недоступен через обычное чтение".into());
    }
    Ok(load(app)?.values.get(key).cloned())
}
/// Читает несколько несекретных ключей за одну расшифровку хранилища.
pub fn get_many(app: &AppHandle, keys: &[&str]) -> Result<BTreeMap<String, String>, String> {
    for key in keys {
        if SECRET_KEYS.contains(key) {
            return Err("Секрет недоступен через обычное чтение".into());
        }
    }
    let state = load(app)?;
    let mut out = BTreeMap::new();
    for key in keys {
        if let Some(value) = state.values.get(*key) {
            out.insert((*key).into(), value.clone());
        }
    }
    Ok(out)
}
pub fn set(app: &AppHandle, key: &str, value: &str) -> Result<(), String> {
    if SECRET_KEYS.contains(&key) {
        return Err("Секрет недоступен через обычную запись".into());
    }
    let _ = load(app)?;
    let _lock = STATE_LOCK.lock().map_err(|_| "Хранилище занято")?;
    let mut state = load_unlocked(app)?;
    state.values.insert(key.into(), value.into());
    save(app, &state, false)
}
#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[test]
    fn dpapi_roundtrip_and_corruption() {
        let data = b"settings-and-secret";
        let mut encrypted = crypt(data, true).unwrap();
        assert!(!encrypted.windows(data.len()).any(|part| part == data));
        assert_eq!(crypt(&encrypted, false).unwrap(), data);
        let index = encrypted.len() / 2;
        encrypted[index] ^= 1;
        assert!(crypt(&encrypted, false).is_err());
    }
    #[test]
    fn view_never_returns_api_keys() {
        let mut state = State::default();
        state.values.insert("hubcapKey".into(), "secret".into());
        state.values.insert("cgs-theme".into(), "oled".into());
        let view = view(state);
        assert!(!view.values.contains_key("hubcapKey"));
        assert!(view.secret_configured["hubcapKey"]);
    }
}
