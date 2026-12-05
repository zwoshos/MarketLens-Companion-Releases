use crate::{addon_branding, forever_lua::assemble, market_v2::{self, atomic_write, file_matches_sha256, Product}, settings, updater::SharedState, wow};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fs, path::{Path, PathBuf}, time::Duration};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all="camelCase")]
pub struct ForeverSettings {
    pub path: Option<String>, pub region: String, pub markets: Vec<String>, pub auto_updates: bool,
    pub interval_minutes: u64, pub setup_completed: bool, pub last_update_at: Option<i64>, pub last_source_at: Option<i64>, pub last_error: Option<String>,
    pub installed_fingerprint: Option<String>,
    pub installed_file_sha256: Option<String>,
}
impl Default for ForeverSettings { fn default()->Self { Self {path:None,region:"eu".into(),markets:vec![],auto_updates:true,interval_minutes:settings::MIN_UPDATE_INTERVAL_MINUTES,setup_completed:false,last_update_at:None,last_source_at:None,last_error:None,installed_fingerprint:None,installed_file_sha256:None} } }
fn path(app:&AppHandle)->Result<PathBuf,String>{Ok(app.path().app_config_dir().map_err(|e|e.to_string())?.join("forever.json"))}
pub(crate) fn load(app:&AppHandle)->Result<ForeverSettings,String>{let p=path(app)?;if !p.exists(){return Ok(ForeverSettings::default());}let bytes=fs::read(p).map_err(|e|e.to_string())?;let raw:Value=serde_json::from_slice(&bytes).map_err(|e|e.to_string())?;let mut current:ForeverSettings=serde_json::from_value(raw.clone()).map_err(|e|e.to_string())?;if raw.get("setupCompleted").is_none(){current.setup_completed=current.path.is_some()&&!current.markets.is_empty()&&current.installed_fingerprint.is_some();if !current.setup_completed{current.auto_updates=false;}}Ok(current)}
fn save(app:&AppHandle,s:&ForeverSettings)->Result<(),String>{atomic_write(&path(app)?,&serde_json::to_vec_pretty(s).map_err(|e|e.to_string())?)}
fn valid_market(region:&str,k:&str)->bool{Product::Forever.accepts_market(region,k)}
fn normalize(input:&str)->Result<PathBuf,String>{let raw=PathBuf::from(input.trim());let candidates=[raw.clone(),raw.join("_forever_")];for candidate in candidates {if let Ok(p)=candidate.canonicalize(){if p.file_name().and_then(|s|s.to_str()).is_some_and(|s|s.eq_ignore_ascii_case("_forever_"))&&(p.join("Wow.exe").is_file()||p.join("WowForever.exe").is_file())&&p.join("Interface").is_dir(){return Ok(p);}}}Err("Select the live _forever_ directory (not Retail or beta).".into())}
fn validate_settings(s:&mut ForeverSettings)->Result<(),String>{if !matches!(s.region.as_str(),"eu"|"us"){return Err("Invalid region".into());}s.markets.sort();s.markets.dedup();if s.markets.len()>12||s.markets.iter().any(|m|!valid_market(&s.region,m)){return Err("Invalid market selection".into());}if s.setup_completed||s.auto_updates{if let Some(p)=&s.path{s.path=Some(normalize(p)?.to_string_lossy().into_owned());}}if (s.setup_completed||s.auto_updates)&&(s.path.is_none()||s.markets.is_empty()){return Err("Select installation and markets before enabling updates".into());}s.interval_minutes=s.interval_minutes.clamp(settings::MIN_UPDATE_INTERVAL_MINUTES,1440);Ok(())}
#[tauri::command]
pub fn normalize_forever_path(path:String)->Result<String,String>{normalize(&path).map(|p|p.to_string_lossy().into_owned())}
#[tauri::command]
pub fn detect_forever_paths()->Vec<String>{wow::installation_candidates().into_iter().filter_map(|p|{let root=if p.file_name().and_then(|n|n.to_str()).is_some_and(|n|n.eq_ignore_ascii_case("_retail_")){p.parent().unwrap_or(&p).to_path_buf()}else{p};normalize(&root.to_string_lossy()).ok().map(|v|v.to_string_lossy().into_owned())}).collect::<BTreeSet<_>>().into_iter().collect()}
#[tauri::command]
pub fn get_forever_settings(app:AppHandle)->Result<ForeverSettings,String>{load(&app)}
#[tauri::command]
pub fn save_forever_settings(app:AppHandle,mut incoming:ForeverSettings)->Result<ForeverSettings,String>{let lock=app.state::<SharedState>().update_lock.clone();let _guard=lock.try_lock_owned().map_err(|_|"Another update is running".to_string())?;if !incoming.setup_completed{incoming.auto_updates=false;}validate_settings(&mut incoming)?;let mut current=load(&app)?;if current.path!=incoming.path||current.region!=incoming.region||current.markets!=incoming.markets{current.installed_fingerprint=None;current.installed_file_sha256=None;current.last_update_at=None;current.last_source_at=None;current.last_error=None;}current.path=incoming.path;current.region=incoming.region;current.markets=incoming.markets;current.auto_updates=incoming.auto_updates;current.interval_minutes=incoming.interval_minutes;current.setup_completed=incoming.setup_completed;save(&app,&current)?;if let Ok(r)=settings::load(&app){crate::tray::sync(&app,&r);}Ok(current)}
#[tauri::command]
pub async fn fetch_forever_catalog(region:String)->Result<Value,String>{
    market_v2::catalog(Product::Forever, &region).await
}
fn install_dir(root:&Path)->Result<PathBuf,String>{let mut dir=root.to_path_buf();for part in ["Interface","AddOns","MarketLens_Data"]{dir.push(part);if dir.exists()&&dir.canonicalize().map_err(|e|e.to_string())?!=dir{return Err("Refusing redirected AddOns directory".into());}if !dir.exists(){fs::create_dir(&dir).map_err(|e|e.to_string())?;}}Ok(dir)}
fn recognized_forever_toc(toc: &str) -> bool {
    let legacy = toc.lines().any(|line| line.trim() == "## Title: MarketLens - Forever Data");
    let current = toc.lines().any(|line| line.trim() == "## X-MarketLens-Product: forever");
    let mut files = toc.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#'));
    (legacy || current) && files.next() == Some("Data.lua") && files.next().is_none()
}
fn data_toc(interface: u64, branding: &addon_branding::Branding) -> String {
    format!("## Interface: {interface}\n{}## Notes: Optional external market data for MarketLens Forever.\n## Author: MarketLens\n## Version: 1.0.0\n## X-MarketLens-Product: forever\nData.lua\n", branding.toc_lines())
}

async fn run_inner(app: &AppHandle, settings: &ForeverSettings) -> Result<(String, i64, String), String> {
    let root = normalize(settings.path.as_deref().ok_or("Select Forever installation")?)?;
    let cache = app.path().app_cache_dir().map_err(|e| e.to_string())?.join("forever-datasets");
    let dir = install_dir(&root)?;
    let toc = dir.join("MarketLens_Data.toc");
    let data = dir.join("Data.lua");
    let icon = dir.join(addon_branding::ICON_FILE);
    let branding = addon_branding::read(dir.parent().ok_or("Invalid AddOns directory")?);
    for path in [&toc, &data, &icon] {
        if fs::symlink_metadata(path).is_ok_and(|metadata| !metadata.is_file()) {
            return Err("Refusing redirected data file".into());
        }
    }
    let previous_toc = match fs::read_to_string(&toc) {
        Ok(value) if recognized_forever_toc(&value) => Some(value),
        Ok(_) => return Err("Existing data addon is not a recognized Forever installation".into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.to_string()),
    };
    let downloaded = market_v2::download(cache, Product::Forever, &settings.region, &settings.markets, |candidate| {
        settings.installed_fingerprint.as_deref() == Some(candidate.manifest.signature.as_str())
            && previous_toc.as_deref() == Some(data_toc(candidate.interface, &branding).as_str())
            && branding.fallback_icon_is_current(&dir)
            && settings.installed_file_sha256.as_deref().is_some_and(|hash| file_matches_sha256(&data, hash))
    }).await?;
    let source = downloaded.manifest.datasets.iter().map(|d| d.source_updated_at).min().ok_or("Empty manifest")?;
    if downloaded.already_installed {
        let hash = settings.installed_file_sha256.clone().ok_or("Missing verified installation")?;
        return Ok((downloaded.manifest.signature, source, hash));
    }

    let contents = assemble(&settings.region, &downloaded.raw_manifest["gameModes"], &downloaded.packages)?;
    let newest = load(app)?;
    if newest.path != settings.path || newest.region != settings.region || newest.markets != settings.markets {
        return Err("Forever selection changed during update".into());
    }
    if branding.icon == addon_branding::FALLBACK_ICON && !branding.fallback_icon_is_current(&dir) {
        atomic_write(&icon, addon_branding::ICON_BYTES)?;
    }
    // One atomic Data.lua replacement activates all selected markets.
    if fs::read(&data).ok().as_deref() != Some(contents.as_bytes()) {
        atomic_write(&data, contents.as_bytes())?;
    }
    let next_toc = data_toc(downloaded.interface, &branding);
    if previous_toc.as_deref() != Some(next_toc.as_str()) {
        atomic_write(&toc, next_toc.as_bytes())?;
    }
    let hash = format!("{:x}", Sha256::digest(contents.as_bytes()));
    downloaded.prune_cache();
    Ok((downloaded.manifest.signature, source, hash))
}
#[tauri::command]
pub fn open_forever_data_folder(app:AppHandle)->Result<(),String>{let s=load(&app)?;if !s.setup_completed{return Err("Forever is not configured".into());}let root=normalize(s.path.as_deref().ok_or("Select Forever installation")?)?;crate::commands::open_folder(install_dir(&root)?)}
#[tauri::command]
pub async fn update_forever(app:AppHandle)->Result<ForeverSettings,String>{let lock=app.state::<SharedState>().update_lock.clone();let _guard=lock.try_lock_owned().map_err(|_|"Another update is running".to_string())?;let s=load(&app)?;if !s.setup_completed{return Err("Forever is not configured".into());}let result=run_inner(&app,&s).await;let mut latest=load(&app)?;if latest.path==s.path&&latest.region==s.region&&latest.markets==s.markets{match &result{Ok((fingerprint,source,file_hash))=>{latest.last_update_at=Some(chrono::Utc::now().timestamp());latest.last_source_at=Some(*source);latest.installed_fingerprint=Some(fingerprint.clone());latest.installed_file_sha256=Some(file_hash.clone());latest.last_error=None;},Err(e)=>latest.last_error=Some(e.clone())}save(&app,&latest)?;if let Ok(r)=settings::load(&app){crate::tray::sync(&app,&r);}}let changed=result.as_ref().is_ok_and(|(fingerprint,_,_)|s.installed_fingerprint.as_ref()!=Some(fingerprint));if changed{if let Ok(r)=settings::load(&app){if r.notifications{let body=if r.language=="en"{"Forever market data updated. Use /reload if the game is running."}else{"Forever-Marktdaten aktualisiert. Falls WoW läuft, /reload verwenden."};let _=app.notification().builder().title("MarketLens Companion").body(body).show();}}}drop(_guard);let _=app.emit("marketlens:settings-changed",());result.map(|_|latest)}
pub fn start_background_loop(app:AppHandle){tauri::async_runtime::spawn(async move{tokio::time::sleep(Duration::from_secs(30)).await;let mut last_attempt=0i64;loop{if let Ok(s)=load(&app){let now=chrono::Utc::now().timestamp();if s.setup_completed&&s.auto_updates&&s.path.is_some()&&!s.markets.is_empty()&&now.saturating_sub(last_attempt.max(s.last_update_at.unwrap_or(0)))>=s.interval_minutes as i64*60 {let running=app.state::<SharedState>().update_lock.try_lock().is_err();if !running{let result=update_forever(app.clone()).await;if !matches!(&result,Err(e) if e=="Another update is running"){last_attempt=now;}}}}tokio::time::sleep(Duration::from_secs(60)).await;}});}

#[cfg(test)]
mod tests {use super::*;#[test]fn recognizes_legacy_and_current_toc(){assert!(recognized_forever_toc("## Title: MarketLens - Forever Data\nData.lua\n"));assert!(recognized_forever_toc("## Title: |cffffffffMarketLens - Data|r\n## X-MarketLens-Product: forever\nData.lua\n"));assert!(!recognized_forever_toc("## Title: MarketLens - Data\n## X-MarketLens-Product: retail\nData.lua\n"));assert!(!recognized_forever_toc("## Title: MarketLens - Forever Data\nData.lua\nOther.lua\n"));}#[test]fn valid_market_selection(){assert!(valid_market("eu","eu:pve:blackwater"));assert!(!valid_market("eu","us:pve:blackwater"));assert!(!valid_market("eu","eu:hardcore:horde"));}}
