use crate::{installer, market_v2::{self, Product}, model::{UpdateEvent, UpdateReport}, settings, tray, wow};
use std::{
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
    let mut markets: Vec<_> = current.selected_realms.iter().map(|id| format!("{}:cr:{id}", current.region)).collect();
    if current.include_commodities {
        markets.push(format!("{}:commodities", current.region));
    }
    let addon_dir = wow::checked_data_addon_dir(&retail_path)?;
    let cache = app.path().app_cache_dir().map_err(|e| e.to_string())?.join("retail-datasets");
    let downloaded = market_v2::download(cache, Product::Retail, &current.region, &markets,
        |manifest| installer::is_current(&addon_dir, manifest, &current.installed)).await
        .map_err(|e| format!("Retail-Marktdaten: {e}"))?;
    let count = downloaded.manifest.datasets.len();
    let source_updated_at = downloaded.manifest.datasets.iter().map(|d| d.source_updated_at).min().ok_or("Empty Retail manifest")?;
    let reused = downloaded.reused;
    let bytes_downloaded = downloaded.downloaded_bytes;
    let mut persisted = settings::load(app)?;

    emit(app, "install", "MarketLens_Data wird atomar aktiviert…", None, count, count);
    let mut outcome = installer::install(addon_dir.clone(), &downloaded, &current.installed)?;

    let now = chrono::Utc::now().timestamp();
    // Keep application preferences separate from the installed dataset state.
    persisted.installed = std::mem::take(&mut outcome.installed);
    persisted.last_update_at = Some(now);
    persisted.last_source_update_at = (source_updated_at > 0).then_some(source_updated_at);
    persisted.last_error = None;
    if let Err(error) = settings::save(app, &persisted) {
        if let Err(rollback) = outcome.rollback() {
            return Err(format!("{error}; could not restore the previous Retail data addon: {rollback}"));
        }
        return Err(error);
    }
    if !downloaded.already_installed { outcome.finish(); }
    downloaded.prune_cache();
    tray::sync(app, &persisted);

    let wow_running = wow::is_wow_running();
    if persisted.notifications && outcome.changed {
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
        changed: outcome.changed,
        downloaded_datasets: count - reused,
        reused_datasets: reused,
        removed_datasets: outcome.removed_count,
        bytes_downloaded,
        installed_datasets: count,
        installed_path: addon_dir.to_string_lossy().to_string(),
        generated_at: downloaded.manifest.generated_at,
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
                let due_after = (current.update_interval_minutes.max(settings::MIN_UPDATE_INTERVAL_MINUTES) * 60) as i64;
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
