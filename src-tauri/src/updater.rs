use crate::{installer, model::{UpdateEvent, UpdateReport}, network::MarketLensClient, settings, tray, wow};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{atomic::{AtomicI64, Ordering}, Arc},
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;
use tokio::sync::Mutex;

pub struct SharedState {
    pub update_lock: Arc<Mutex<()>>,
    pub last_attempt: Arc<AtomicI64>,
}

impl Default for SharedState {
    fn default() -> Self {
        Self {
            update_lock: Arc::new(Mutex::new(())),
            last_attempt: Arc::new(AtomicI64::new(0)),
        }
    }
}

pub async fn run_update(app: AppHandle) -> Result<UpdateReport, String> {
    let shared = app.state::<SharedState>();
    let lock = shared.update_lock.clone();
    let last_attempt = shared.last_attempt.clone();
    drop(shared);

    let _guard = lock
        .try_lock_owned()
        .map_err(|_| "Eine MarketLens-Aktualisierung läuft bereits.".to_string())?;

    last_attempt.store(chrono::Utc::now().timestamp(), Ordering::Relaxed);
    match run_update_inner(&app).await {
        Ok(report) => {
            let _ = app.emit("marketlens:update", UpdateEvent {
                phase: "done".to_string(),
                message: if report.changed { "MarketLens_Data wurde aktualisiert.".to_string() } else { "MarketLens-Daten sind bereits aktuell.".to_string() },
                dataset_id: None,
                completed: report.installed_datasets,
                total: report.installed_datasets,
                changed: Some(report.changed),
                wow_running: Some(report.wow_running),
            });
            Ok(report)
        }
        Err(error) => {
            if let Ok(mut current) = settings::load(&app) {
                current.last_error = Some(error.clone());
                let _ = settings::save(&app, &current);
                tray::sync(&app, &current);
            }
            let _ = app.emit("marketlens:update", UpdateEvent {
                phase: "error".to_string(),
                message: error.clone(),
                dataset_id: None,
                completed: 0,
                total: 0,
                changed: None,
                wow_running: None,
            });
            Err(error)
        }
    }
}

async fn run_update_inner(app: &AppHandle) -> Result<UpdateReport, String> {
    let mut current = settings::load(app)?;
    if !current.setup_completed { return Err("Retail is not configured".into()); }
    let wow_path_raw = current
        .wow_path
        .as_deref()
        .ok_or_else(|| "Bitte zuerst den World-of-Warcraft-Retail-Ordner auswählen.".to_string())?;
    let retail_path = wow::normalize_wow_path(wow_path_raw)?;
    current.wow_path = Some(retail_path.to_string_lossy().to_string());

    emit(app, "manifest", "Signiertes MarketLens-Manifest wird geprüft…", None, 0, 0);
    let client = MarketLensClient::new()?;
    let data_schema = wow::preferred_data_schema(&retail_path);
    let manifest = client.fetch_manifest(&current, data_schema).await?;
    let descriptors = installer::select_descriptors(&manifest, &current)?;
    let addon_dir = wow::checked_data_addon_dir(&retail_path)?;

    let mut staged: HashMap<String, PathBuf> = HashMap::new();
    let mut staging_dir: Option<PathBuf> = None;
    let mut downloaded = 0usize;
    let mut reused = 0usize;
    let mut bytes_downloaded = 0u64;

    for (index, descriptor) in descriptors.iter().enumerate() {
        if installer::is_reusable(&current, descriptor, &addon_dir) {
            reused += 1;
            emit(
                app,
                "download",
                "Unverändertes Dataset wird weiterverwendet.",
                Some(descriptor.id.clone()),
                index + 1,
                descriptors.len(),
            );
            continue;
        }

        emit(
            app,
            "download",
            "Dataset wird von MarketLens geladen und geprüft…",
            Some(descriptor.id.clone()),
            index,
            descriptors.len(),
        );
        let compressed = client.download_dataset(descriptor).await?;
        bytes_downloaded += compressed.len() as u64;
        let staging = match &staging_dir {
            Some(path) => path.clone(),
            None => {
                let created = installer::create_staging_dir(&addon_dir)?;
                staging_dir = Some(created.clone());
                created
            }
        };
        let staged_path = match installer::stage_dataset(&staging, descriptor, &compressed) {
            Ok(path) => path,
            Err(error) => {
                if let Some(path) = &staging_dir {
                    installer::cleanup_staging(path);
                }
                return Err(error);
            }
        };
        staged.insert(descriptor.id.clone(), staged_path);
        downloaded += 1;
        emit(
            app,
            "download",
            "Dataset erfolgreich verifiziert.",
            Some(descriptor.id.clone()),
            index + 1,
            descriptors.len(),
        );
    }

    let healthy = installer::installation_healthy(&current, &addon_dir, &descriptors, manifest.schema);
    let needs_activation = downloaded > 0 || !healthy;
    let previous_ids: std::collections::HashSet<String> = current.installed.keys().cloned().collect();
    let desired_ids: std::collections::HashSet<String> = descriptors.iter().map(|item| item.id.clone()).collect();
    let selection_changed = previous_ids != desired_ids;

    let (removed, installed_path) = if needs_activation || selection_changed {
        emit(app, "install", "MarketLens_Data wird atomar aktiviert…", None, 0, descriptors.len());
        let outcome = match installer::commit(&retail_path, &current, &manifest, &descriptors, &staged) {
            Ok(outcome) => outcome,
            Err(error) => {
                if let Some(path) = &staging_dir {
                    installer::cleanup_staging(path);
                }
                return Err(error);
            }
        };
        current.installed = outcome.installed;
        (outcome.removed_count, outcome.installed_path)
    } else {
        (0, addon_dir.clone())
    };

    if let Some(path) = &staging_dir {
        installer::cleanup_staging(path);
    }

    let now = chrono::Utc::now().timestamp();
    let source_updated_at = descriptors.iter().map(|descriptor| descriptor.source_updated_at).max().unwrap_or(0);

    // A download can take a while. Merge runtime/install results into the latest
    // persisted user settings instead of overwriting changes made while it ran.
    let installed_state = current.installed.clone();
    let mut persisted = settings::load(app)?;
    persisted.installed = installed_state;
    persisted.last_update_at = Some(now);
    persisted.last_source_update_at = (source_updated_at > 0).then_some(source_updated_at);
    persisted.last_error = None;
    settings::save(app, &persisted)?;
    tray::sync(app, &persisted);

    let wow_running = wow::is_wow_running();
    if persisted.notifications && (downloaded > 0 || selection_changed || !healthy) {
        let body = if wow_running {
            if persisted.language == "en" {
                "Market data updated. Use /reload in World of Warcraft to load the new data."
            } else {
                "Marktdaten aktualisiert. Nutze /reload in World of Warcraft, um die neuen Daten zu laden."
            }
        } else if persisted.language == "en" {
            "MarketLens market data has been updated."
        } else {
            "MarketLens-Marktdaten wurden aktualisiert."
        };
        let _ = app
            .notification()
            .builder()
            .title("MarketLens Companion")
            .body(body)
            .show();
    }

    Ok(UpdateReport {
        changed: downloaded > 0 || selection_changed || !healthy,
        downloaded_datasets: downloaded,
        reused_datasets: reused,
        removed_datasets: removed,
        bytes_downloaded,
        installed_datasets: descriptors.len(),
        installed_path: installed_path.to_string_lossy().to_string(),
        generated_at: manifest.generated_at,
        source_updated_at,
        wow_running,
    })
}

pub fn start_background_loop(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(20)).await;
        loop {
            let current = match settings::load(&app) {
                Ok(settings) => settings,
                Err(_) => {
                    tokio::time::sleep(Duration::from_secs(60)).await;
                    continue;
                }
            };

            if current.setup_completed && current.auto_updates && current.wow_path.is_some() {
                let shared = app.state::<SharedState>();
                let last_attempt = shared.last_attempt.load(Ordering::Relaxed);
                let running = shared.update_lock.try_lock().is_err();
                drop(shared);

                let last_success = current.last_update_at.unwrap_or(0);
                let reference = last_success.max(last_attempt);
                let due_after = (current.update_interval_minutes.max(15) * 60) as i64;
                if !running && chrono::Utc::now().timestamp().saturating_sub(reference) >= due_after {
                    let _ = run_update(app.clone()).await;
                }
            }

            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    });
}

fn emit(
    app: &AppHandle,
    phase: &str,
    message: &str,
    dataset_id: Option<String>,
    completed: usize,
    total: usize,
) {
    let _ = app.emit("marketlens:update", UpdateEvent {
        phase: phase.to_string(),
        message: message.to_string(),
        dataset_id,
        completed,
        total,
        changed: None,
        wow_running: None,
    });
}
