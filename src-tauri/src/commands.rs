use crate::{
    constants::{API_BASE_URL, EMBEDDED_PUBLIC_KEY_B64},
    model::{AppStatePayload, Catalog, DetectedRealm, Settings, UpdateReport},
    network::MarketLensClient,
    security,
    settings,
    tray,
    updater,
    wow,
};
use std::{path::PathBuf, process::Command};
use tauri::{AppHandle, Manager};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_opener::OpenerExt;

#[tauri::command]
pub fn get_app_state(app: AppHandle) -> Result<AppStatePayload, String> {
    let mut current = settings::load(&app)?;
    // On first launch the wizard presents defaults. Saving settings applies autostart.
    // For existing installs, reflect changes made in Windows itself.
    if settings::settings_path(&app)?.is_file() {
        if let Ok(enabled) = app.autolaunch().is_enabled() {
            if current.start_with_windows != enabled {
                current.start_with_windows = enabled;
                let _ = settings::save(&app, &current);
            }
        }
    }
    build_state(&app, current)
}

#[tauri::command]
pub fn open_project_website(app: AppHandle) -> Result<(), String> {
    app.opener()
        .open_url("https://wow-codex.de/", None::<&str>)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn save_settings(app: AppHandle, mut incoming: Settings) -> Result<AppStatePayload, String> {
    let lock = app.state::<updater::SharedState>().update_lock.clone();
    let _guard = lock.try_lock_owned().map_err(|_| "An update is running".to_string())?;
    crate::settings::sanitize(&mut incoming);

    // Never accept runtime/install state from the webview. Only user-editable settings
    // are merged; installed dataset metadata and timestamps remain Rust-owned.
    let mut settings = crate::settings::load(&app)?;
    settings.wow_path = incoming.wow_path;
    settings.region = incoming.region;
    settings.selected_realms = incoming.selected_realms;
    settings.include_commodities = incoming.include_commodities;
    settings.features = incoming.features;
    settings.auto_updates = incoming.auto_updates;
    settings.update_interval_minutes = incoming.update_interval_minutes;
    settings.start_with_windows = incoming.start_with_windows;
    settings.notifications = incoming.notifications;
    settings.launch_minimized = incoming.launch_minimized;
    settings.language = incoming.language;
    settings.setup_completed = incoming.setup_completed;
    crate::settings::sanitize(&mut settings);

    if !settings.setup_completed { settings.auto_updates = false; }
    if settings.setup_completed {
    if let Some(path) = settings.wow_path.clone() {
        let normalized = wow::normalize_wow_path(&path)?;
        settings.wow_path = Some(normalized.to_string_lossy().to_string());
    } else { return Err("Select a Retail installation".into()); }
    }

    if settings.setup_completed && !settings.features.current && !settings.features.history {
        return Err("Mindestens ein Datentyp muss aktiviert bleiben.".to_string());
    }
    if settings.setup_completed && !settings.include_commodities && settings.selected_realms.is_empty() {
        return Err("Mindestens Commodities oder ein Connected Realm muss ausgewählt sein.".to_string());
    }

    let autostart_enabled = app.autolaunch().is_enabled().unwrap_or(false);
    if settings.start_with_windows != autostart_enabled {
        if settings.start_with_windows {
            app.autolaunch()
                .enable()
                .map_err(|error| format!("Windows-Autostart konnte nicht aktiviert werden: {error}"))?;
        } else {
            app.autolaunch()
                .disable()
                .map_err(|error| format!("Windows-Autostart konnte nicht deaktiviert werden: {error}"))?;
        }
    }

    crate::settings::save(&app, &settings)?;
    tray::sync(&app, &settings);
    drop(_guard);
    build_state(&app, settings)
}

#[tauri::command]
pub fn detect_wow_paths() -> Vec<String> {
    wow::detect_wow_paths()
        .into_iter()
        .map(|path| path.to_string_lossy().to_string())
        .collect()
}

#[tauri::command]
pub fn normalize_wow_path(path: String) -> Result<String, String> {
    wow::normalize_wow_path(&path).map(|path| path.to_string_lossy().to_string())
}

#[tauri::command]
pub fn detect_saved_realms(app: AppHandle, wow_path: Option<String>) -> Result<Vec<DetectedRealm>, String> {
    let current = settings::load(&app)?;
    let chosen = wow_path.or(current.wow_path);
    let path = chosen
        .as_deref()
        .ok_or_else(|| "Bitte zuerst den World-of-Warcraft-Retail-Ordner auswählen.".to_string())?;
    let path = wow::normalize_wow_path(path)?;
    wow::detect_saved_realms(&path)
}

#[tauri::command]
pub async fn fetch_catalog(app: AppHandle, region: String, wow_path: Option<String>) -> Result<Catalog, String> {
    let region = region.trim().to_ascii_lowercase();
    if region.is_empty() || !region.chars().all(|character| character.is_ascii_alphabetic()) {
        return Err("Ungültige Region.".to_string());
    }
    let preferred_schema = wow_path.or_else(|| settings::load(&app).ok().and_then(|current| current.wow_path))
        .and_then(|path| wow::normalize_wow_path(&path).ok())
        .map(|retail| wow::preferred_data_schema(&retail))
        .unwrap_or(crate::constants::FALLBACK_DATA_SCHEMA);

    let client = MarketLensClient::new()?;
    match client.fetch_catalog(&region, preferred_schema).await {
        Ok(catalog) => Ok(catalog),
        Err(error) if preferred_schema > crate::constants::FALLBACK_DATA_SCHEMA => {
            client.fetch_catalog(&region, crate::constants::FALLBACK_DATA_SCHEMA).await.map_err(|fallback| {
                format!("{error} Fallback auf Schema 1 ebenfalls fehlgeschlagen: {fallback}")
            })
        }
        Err(error) => Err(error),
    }
}

#[tauri::command]
pub async fn update_now(app: AppHandle) -> Result<UpdateReport, String> {
    updater::run_update(app).await
}

#[tauri::command]
pub fn open_data_folder(app: AppHandle) -> Result<(), String> {
    let current = settings::load(&app)?;
    let path = current
        .wow_path
        .as_deref()
        .ok_or_else(|| "Bitte zuerst den World-of-Warcraft-Retail-Ordner auswählen.".to_string())?;
    let retail = wow::normalize_wow_path(path)?;
    let data_dir = wow::checked_data_addon_dir(&retail)?;
    std::fs::create_dir_all(&data_dir)
        .map_err(|error| format!("MarketLens_Data-Ordner konnte nicht erstellt werden: {error}"))?;
    open_folder(data_dir)
}

fn build_state(app: &AppHandle, settings: Settings) -> Result<AppStatePayload, String> {
    let wow_path_valid = settings
        .wow_path
        .as_deref()
        .map(PathBuf::from)
        .is_some_and(|path| wow::is_valid_retail_path(&path));
    let shared = app.state::<updater::SharedState>();
    let update_running = shared.update_lock.try_lock().is_err();

    Ok(AppStatePayload {
        settings,
        api_base_url: API_BASE_URL.to_string(),
        embedded_public_key: EMBEDDED_PUBLIC_KEY_B64.to_string(),
        public_key_fingerprint: security::public_key_fingerprint(),
        wow_path_valid,
        wow_running: wow::is_wow_running(),
        update_running,
    })
}

pub(crate) fn open_folder(path: PathBuf) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        Command::new("explorer.exe")
            .arg(wow::shell_path(path))
            .spawn()
            .map_err(|error| format!("Explorer konnte nicht geöffnet werden: {error}"))?;
        return Ok(());
    }

    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(path)
            .spawn()
            .map_err(|error| format!("Ordner konnte nicht geöffnet werden: {error}"))?;
        return Ok(());
    }

    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map_err(|error| format!("Ordner konnte nicht geöffnet werden: {error}"))?;
        Ok(())
    }
}
