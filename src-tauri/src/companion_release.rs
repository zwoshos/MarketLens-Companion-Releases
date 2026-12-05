use reqwest::{redirect::Policy, Client};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tauri::AppHandle;
use tauri_plugin_opener::OpenerExt;

const RELEASE_API: &str = "https://api.github.com/repos/zwoshos/MarketLens-Companion-Releases/releases/latest";
const DOWNLOADS_URL: &str = "https://github.com/zwoshos/MarketLens-Companion-Releases/releases";

#[derive(Deserialize)]
struct PublicRelease {
    tag_name: String,
    draft: bool,
    prerelease: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionUpdate {
    version: String,
    download_url: &'static str,
}

fn newer_release(installed: &Version, release: PublicRelease) -> Option<CompanionUpdate> {
    if release.draft || release.prerelease {
        return None;
    }
    let tag = release.tag_name.strip_prefix('v').unwrap_or(&release.tag_name);
    let latest = Version::parse(tag).ok()?;
    if !latest.pre.is_empty() || !latest.cmp_precedence(installed).is_gt() {
        return None;
    }
    Some(CompanionUpdate { version: latest.to_string(), download_url: DOWNLOADS_URL })
}

#[tauri::command]
pub async fn check_companion_update(app: AppHandle) -> Result<Option<CompanionUpdate>, String> {
    let release = Client::builder()
        .user_agent("MarketLens-Companion")
        .redirect(Policy::none())
        .timeout(Duration::from_secs(8))
        .build().map_err(|error| error.to_string())?
        .get(RELEASE_API)
        .header("Accept", "application/vnd.github+json")
        .send().await.map_err(|error| error.to_string())?
        .error_for_status().map_err(|error| error.to_string())?
        .json::<PublicRelease>().await.map_err(|error| error.to_string())?;
    Ok(newer_release(&app.package_info().version, release))
}

#[tauri::command]
pub fn open_companion_downloads(app: AppHandle) -> Result<(), String> {
    app.opener().open_url(DOWNLOADS_URL, None::<&str>).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str) -> PublicRelease {
        PublicRelease { tag_name: tag.into(), draft: false, prerelease: false }
    }

    #[test]
    fn only_a_newer_stable_version_links_to_the_official_download_page() {
        let installed = Version::parse("2.0.9").unwrap();
        let update = newer_release(&installed, release("v2.0.10")).unwrap();
        assert_eq!(update.version, "2.0.10");
        assert_eq!(update.download_url, "https://github.com/zwoshos/MarketLens-Companion-Releases/releases");
        for tag in ["v2.0.1", "v2.0.9", "2.0.9+rebuild", "v2.1.0-beta.1", "preview"] {
            assert!(newer_release(&installed, release(tag)).is_none(), "{tag} must not trigger an update");
        }
        assert!(newer_release(&installed, PublicRelease { draft: true, ..release("v2.1.0") }).is_none());
        assert!(newer_release(&installed, PublicRelease { prerelease: true, ..release("v2.1.0") }).is_none());
        assert!(newer_release(&Version::parse("2.1.0-rc.1").unwrap(), release("v2.1.0")).is_some());
    }
}
