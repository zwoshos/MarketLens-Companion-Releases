use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FeatureSettings {
    pub current: bool,
    pub history: bool,
}

impl Default for FeatureSettings {
    fn default() -> Self {
        Self {
            current: true,
            history: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledDataset {
    pub id: String,
    pub version: u64,
    pub feature: String,
    pub remote_sha256: String,
    pub local_file: String,
    pub source_updated_at: i64,
    pub item_count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub wow_path: Option<String>,
    pub region: String,
    pub selected_realms: Vec<u64>,
    pub include_commodities: bool,
    pub features: FeatureSettings,
    pub auto_updates: bool,
    pub update_interval_minutes: u64,
    pub start_with_windows: bool,
    pub notifications: bool,
    pub launch_minimized: bool,
    pub language: String,
    pub setup_completed: bool,
    #[serde(default)]
    pub installed: HashMap<String, InstalledDataset>,
    pub last_update_at: Option<i64>,
    pub last_source_update_at: Option<i64>,
    pub last_error: Option<String>,
}

#[cfg(target_os = "windows")]
fn system_language() -> String {
    let language = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
    if language & 0x03ff == 0x07 { "de".into() } else { "en".into() }
}

#[cfg(not(target_os = "windows"))]
fn system_language() -> String {
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty()).unwrap_or_default();
    let primary = locale.split(['-', '_', '.', '@']).next().unwrap_or("");
    if primary.eq_ignore_ascii_case("de") { "de".into() } else { "en".into() }
}

impl Default for Settings {
    fn default() -> Self {
        let language = system_language();

        Self {
            wow_path: None,
            region: "eu".to_string(),
            selected_realms: Vec::new(),
            include_commodities: true,
            features: FeatureSettings::default(),
            auto_updates: true,
            update_interval_minutes: 60,
            start_with_windows: true,
            notifications: false,
            launch_minimized: true,
            language,
            setup_completed: false,
            installed: HashMap::new(),
            last_update_at: None,
            last_source_update_at: None,
            last_error: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DatasetDescriptor {
    pub id: String,
    pub feature: String,
    pub schema: u32,
    pub version: u64,
    pub generated_at: i64,
    pub source_updated_at: i64,
    pub item_count: u64,
    pub size: u64,
    pub sha256: String,
    pub format: String,
    pub compression: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogRealm {
    pub id: u64,
    pub name: String,
    pub slug: Option<String>,
    pub locale: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogConnectedRealm {
    pub id: u64,
    pub name: Option<String>,
    pub realms: Vec<CatalogRealm>,
    pub available: bool,
    #[serde(default)]
    pub datasets: Vec<DatasetDescriptor>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogCommodity {
    pub source_id: u64,
    pub available: bool,
    pub source_updated_at: i64,
    #[serde(default)]
    pub datasets: Vec<DatasetDescriptor>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogRegion {
    pub commodities: Option<CatalogCommodity>,
    #[serde(default)]
    pub connected_realms: Vec<CatalogConnectedRealm>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    pub schema: u32,
    pub generated_at: i64,
    pub regions: HashMap<String, CatalogRegion>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub schema: u32,
    pub region: String,
    pub generated_at: i64,
    pub signature_algorithm: String,
    pub public_key: String,
    #[serde(default)]
    pub datasets: Vec<DatasetDescriptor>,
    pub signature: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppStatePayload {
    pub settings: Settings,
    pub api_base_url: String,
    pub embedded_public_key: String,
    pub public_key_fingerprint: String,
    pub wow_path_valid: bool,
    pub wow_running: bool,
    pub update_running: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedRealm {
    pub id: Option<u64>,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateReport {
    pub changed: bool,
    pub downloaded_datasets: usize,
    pub reused_datasets: usize,
    pub removed_datasets: usize,
    pub bytes_downloaded: u64,
    pub installed_datasets: usize,
    pub installed_path: String,
    pub generated_at: i64,
    pub source_updated_at: i64,
    pub wow_running: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateEvent {
    pub phase: String,
    pub message: String,
    pub dataset_id: Option<String>,
    pub completed: usize,
    pub total: usize,
    pub changed: Option<bool>,
    pub wow_running: Option<bool>,
}

#[cfg(test)]
mod tests {
    use super::Settings;
    use crate::forever::ForeverSettings;

    #[test]
    fn first_setup_defaults_enable_hourly_updates_and_minimized_autostart() {
        let retail = Settings::default();
        let forever = ForeverSettings::default();

        assert!(retail.auto_updates);
        assert_eq!(retail.update_interval_minutes, 60);
        assert!(forever.auto_updates);
        assert_eq!(forever.interval_minutes, 60);
        assert!(retail.start_with_windows);
        assert!(retail.launch_minimized);
        assert!(!retail.notifications);
        assert!(!retail.setup_completed);
        assert!(!forever.setup_completed);
    }
}
