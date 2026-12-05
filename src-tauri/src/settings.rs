use crate::model::Settings;
use std::{fs, io::{self, Write}, path::{Path, PathBuf}};
use tauri::{AppHandle, Manager};
use uuid::Uuid;

pub const MIN_UPDATE_INTERVAL_MINUTES: u64 = 5;

pub fn load(app: &AppHandle) -> Result<Settings, String> {
    let path = settings_path(app)?;
    if !path.is_file() {
        return Ok(Settings::default());
    }

    let bytes = fs::read(&path).map_err(|error| format!("Einstellungen konnten nicht gelesen werden: {error}"))?;
    let had_setup_flag = serde_json::from_slice::<serde_json::Value>(&bytes)
        .ok()
        .and_then(|value| value.get("setupCompleted").cloned())
        .is_some();
    let mut settings: Settings = serde_json::from_slice(&bytes)
        .map_err(|error| format!("Einstellungen sind beschädigt: {error}"))?;
    sanitize(&mut settings);

    // Migration for Companion 1.0 installations created before the first-run
    // wizard existed. A configured installation must not unexpectedly reopen
    // onboarding after an update.
    if !had_setup_flag
        && settings.wow_path.is_some()
        && (!settings.installed.is_empty() || !settings.selected_realms.is_empty())
    {
        settings.setup_completed = true;
        let _ = save(app, &settings);
    }

    Ok(settings)
}

pub fn save(app: &AppHandle, settings: &Settings) -> Result<(), String> {
    let mut normalized = settings.clone();
    sanitize(&mut normalized);

    let path = settings_path(app)?;
    let parent = path.parent().ok_or_else(|| "Ungültiger Konfigurationspfad.".to_string())?;
    fs::create_dir_all(parent).map_err(|error| format!("Konfigurationsordner konnte nicht erstellt werden: {error}"))?;

    let tmp = parent.join(format!("settings-{}.tmp", Uuid::new_v4()));
    let json = serde_json::to_vec_pretty(&normalized)
        .map_err(|error| format!("Einstellungen konnten nicht serialisiert werden: {error}"))?;

    let mut file = fs::File::create(&tmp).map_err(|error| format!("Temporäre Einstellungsdatei konnte nicht angelegt werden: {error}"))?;
    file.write_all(&json).map_err(|error| format!("Einstellungen konnten nicht geschrieben werden: {error}"))?;
    file.flush().map_err(|error| format!("Einstellungen konnten nicht geschrieben werden: {error}"))?;
    drop(file);

    if let Err(error) = replace_file_atomic(&tmp, &path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Neue Einstellungen konnten nicht atomar aktiviert werden: {error}"));
    }

    Ok(())
}

pub fn settings_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|error| format!("App-Konfigurationspfad ist nicht verfügbar: {error}"))?;
    Ok(dir.join("settings.json"))
}

pub fn sanitize(settings: &mut Settings) {
    settings.region = settings.region.trim().to_ascii_lowercase();
    if settings.region.is_empty() {
        settings.region = "eu".to_string();
    }

    settings.selected_realms.sort_unstable();
    settings.selected_realms.dedup();
    settings.update_interval_minutes = settings.update_interval_minutes.clamp(MIN_UPDATE_INTERVAL_MINUTES, 1440);
    settings.language = match settings.language.to_ascii_lowercase().as_str() {
        "de" => "de".to_string(),
        _ => "en".to_string(),
    };
}

#[cfg(target_os = "windows")]
pub(crate) fn replace_file_atomic(source: &Path, target: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_REPLACE_EXISTING,
    };

    let source_wide: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
    let target_wide: Vec<u16> = target.as_os_str().encode_wide().chain(Some(0)).collect();
    let result = unsafe {
        MoveFileExW(
            source_wide.as_ptr(),
            target_wide.as_ptr(),
            MOVEFILE_REPLACE_EXISTING,
        )
    };
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn replace_file_atomic(source: &Path, target: &Path) -> io::Result<()> {
    fs::rename(source, target)
}
