use crate::{
    addon_branding,
    forever_lua::assemble_retail,
    market_v2::{atomic_write, file_matches_sha256, MarketDownload},
    model::InstalledDataset,
};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, fs, path::{Path, PathBuf}};
use uuid::Uuid;

pub(crate) struct InstallOutcome {
    pub(crate) installed: HashMap<String, InstalledDataset>,
    pub(crate) removed_count: usize,
    pub(crate) changed: bool,
    activation: Option<TocActivation>,
    file: PathBuf,
}

struct TocActivation {
    toc: PathBuf,
    previous: Option<PathBuf>,
}

impl InstallOutcome {
    pub(crate) fn rollback(&mut self) -> Result<(), String> {
        let Some(activation) = self.activation.take() else {
            return Ok(());
        };
        match activation.previous {
            Some(previous) => crate::settings::replace_file_atomic(&previous, &activation.toc),
            None => fs::remove_file(&activation.toc),
        }.map_err(|error| error.to_string())
    }

    pub(crate) fn finish(&mut self) {
        if let Some(previous) = self.activation.take().and_then(|activation| activation.previous) {
            let _ = fs::remove_file(previous);
        }
        // Cleaning stale generated files is best-effort after activation.
        if let Some(directory) = self.file.parent() {
            for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
                let path = entry.path();
                if path != self.file
                    && entry.file_name().to_str().is_some_and(retail_data_file)
                    && entry.file_type().is_ok_and(|kind| kind.is_file())
                {
                    let _ = fs::remove_file(path);
                }
            }
        }
    }
}

fn regular_or_missing(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if !meta.is_file() => Err(format!("Refusing redirected or non-file path: {}", path.display())),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

fn retail_data_file(file: &str) -> bool {
    file.strip_prefix("RetailData_")
        .and_then(|name| name.strip_suffix(".lua"))
        .is_some_and(|id| id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn owned_toc(toc: &str) -> bool {
    let markers = toc.lines().map(str::trim).collect::<Vec<_>>();
    let files = markers.iter().copied().filter(|line| !line.is_empty() && !line.starts_with('#')).collect::<Vec<_>>();
    let product = markers.iter().find_map(|line| line.strip_prefix("## X-MarketLens-Product:")).map(str::trim);
    if product == Some("retail") {
        return files.len() == 1 && retail_data_file(files[0]);
    }
    // The old Companion named data and metadata files with restricted basename prefixes.
    // Accept its generated TOC only as an upgrade input. The new TOC never loads those files.
    product.is_none() && markers.iter().any(|line| matches!(*line, "## X-MarketLens-Schema: 1" | "## X-MarketLens-Schema: 2"))
        && files.first().is_some_and(|f| f.starts_with("Metadata_") && f.ends_with(".lua"))
        && files.iter().skip(1).all(|f| f.starts_with("ML_") && f.ends_with(".lua"))
        && files.iter().all(|f| f.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')))
}

fn toc_contents(interface: u64, branding: &addon_branding::Branding, filename: &str) -> String {
    format!("## Interface: {interface}\n{}## Notes: Verified MarketLens Retail market data.\n## Author: MarketLens\n## X-MarketLens-Product: retail\n## X-MarketLens-Schema: 2\n{filename}\n", branding.toc_lines())
}

pub(crate) fn is_current(directory: &Path, download: &MarketDownload, installed: &HashMap<String, InstalledDataset>) -> bool {
    let Some(stored) = installed.values().next() else { return false; };
    let filename = &stored.local_file;
    if !retail_data_file(filename) || installed.len() != download.manifest.datasets.len()
        || !download.manifest.datasets.iter().all(|d| installed.get(&d.id).is_some_and(|p|
            p.local_file == *filename && p.version == d.version && p.source_updated_at == d.source_updated_at
                && p.remote_sha256 == d.sha256 && p.feature == d.feature && p.item_count == d.item_count
                && (!d.id.contains(":cr:") || p.realm_names.is_some())))
    {
        return false;
    }
    let Some(parent) = directory.parent() else { return false; };
    let branding = addon_branding::read(parent);
    let toc = directory.join("MarketLens_Data.toc");
    let expected_toc = toc_contents(download.interface, &branding, filename);
    let expected_hash = &filename["RetailData_".len()..][..64];
    fs::symlink_metadata(&toc).is_ok_and(|m| m.is_file())
        && fs::read_to_string(toc).ok().as_deref() == Some(expected_toc.as_str())
        && branding.fallback_icon_is_current(directory)
        && file_matches_sha256(&directory.join(filename), expected_hash)
}

fn publish(directory: &Path, interface: u64, contents: &str) -> Result<(String, bool, Option<TocActivation>), String> {
    let toc = directory.join("MarketLens_Data.toc");
    regular_or_missing(&toc)?;
    let previous_toc = match fs::read_to_string(&toc) {
        Ok(value) if owned_toc(&value) => Some(value),
        Ok(_) => return Err("Existing data addon is not a recognized Retail installation".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.to_string()),
    };
    let hash = format!("{:x}", Sha256::digest(contents));
    let filename = format!("RetailData_{hash}.lua");
    let file = directory.join(&filename);
    regular_or_missing(&file)?;
    let branding = addon_branding::read(directory.parent().ok_or("Invalid AddOns directory")?);
    fs::create_dir_all(directory).map_err(|e| e.to_string())?;
    if branding.icon == addon_branding::FALLBACK_ICON {
        let icon = directory.join(addon_branding::ICON_FILE);
        regular_or_missing(&icon)?;
        if fs::read(&icon).ok().as_deref() != Some(addon_branding::ICON_BYTES) {
            atomic_write(&icon, addon_branding::ICON_BYTES)?;
        }
    }

    let next_toc = toc_contents(interface, &branding, &filename);
    let file_changed = fs::read(&file).ok().as_deref() != Some(contents.as_bytes());
    if file_changed {
        atomic_write(&file, contents.as_bytes())?;
    }

    let activation = if previous_toc.as_deref() == Some(next_toc.as_str()) {
        None
    } else {
        let backup = previous_toc.as_ref().map(|text| {
            let path = directory.join(format!(".marketlens-{}.toc", Uuid::new_v4()));
            atomic_write(&path, text.as_bytes()).map(|_| path)
        }).transpose()?;
        // The only activation point is the TOC rename. Every earlier failure
        // leaves the previous TOC referencing its original data.
        if let Err(error) = atomic_write(&toc, next_toc.as_bytes()) {
            if let Some(path) = backup {
                let _ = fs::remove_file(path);
            }
            return Err(error);
        }
        Some(TocActivation { toc, previous: backup })
    };
    Ok((filename, file_changed || activation.is_some(), activation))
}

pub(crate) fn install(
    directory: PathBuf,
    downloaded: &MarketDownload,
    previous: &HashMap<String, InstalledDataset>,
) -> Result<InstallOutcome, String> {
    if downloaded.already_installed {
        let stored = previous.values().next().ok_or("Missing verified installation")?;
        return Ok(InstallOutcome {
            installed: previous.clone(), removed_count: 0, changed: false, activation: None,
            file: directory.join(&stored.local_file),
        });
    }
    for descriptor in &downloaded.manifest.datasets {
        if previous.get(&descriptor.id).is_some_and(|p| {
            descriptor.source_updated_at < p.source_updated_at || descriptor.version < p.version
        }) {
            return Err(format!("Market data regressed for {}", descriptor.id));
        }
    }
    let contents = assemble_retail(&downloaded.packages)?;
    let (filename, changed, activation) = publish(&directory, downloaded.interface, &contents)?;
    let installed: HashMap<_, _> = downloaded.manifest.datasets.iter().map(|d| {
        // Read names from the same verified package that supplies the prices.
        let realm_names = d.id.contains(":cr:").then(|| downloaded.packages.iter()
            .find(|(market, _)| market == &d.id)
            .and_then(|(_, package)| package["meta"]["realmMembers"].as_array())
            .into_iter().flatten()
            .filter_map(|realm| realm["name"].as_str().map(str::trim).filter(|name| !name.is_empty()))
            .map(str::to_owned)
            .collect());
        (d.id.clone(), InstalledDataset {
            id: d.id.clone(),
            version: d.version,
            feature: d.feature.clone(),
            remote_sha256: d.sha256.clone(),
            local_file: filename.clone(),
            source_updated_at: d.source_updated_at,
            item_count: d.item_count,
            realm_names,
        })
    }).collect();
    let removed_count = previous.keys().filter(|key| !installed.contains_key(*key)).count();
    Ok(InstallOutcome { installed, removed_count, changed, activation, file: directory.join(filename) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_addon_upgrade_activates_only_a_complete_retail_file() {
        let root = std::env::temp_dir().join(format!("retail-v2-install-{}", Uuid::new_v4()));
        let dir = root.join("MarketLens_Data");
        fs::create_dir_all(&dir).unwrap();
        let toc = dir.join("MarketLens_Data.toc");
        let legacy = "## X-MarketLens-Schema: 2\nMetadata_legacy.lua\nML_legacy.lua\n";
        fs::write(&toc, legacy).unwrap();
        let (file, changed, activation) = publish(&dir, 120107, "MarketLensRetailData={}").unwrap();
        assert!(changed);
        assert!(fs::read_to_string(&toc).unwrap().ends_with(&format!("{file}\n")));
        assert_eq!(fs::read_to_string(dir.join(&file)).unwrap(), "MarketLensRetailData={}");
        assert!(!publish(&dir, 120107, "MarketLensRetailData={}").unwrap().1);
        let mut outcome = InstallOutcome {
            installed: HashMap::new(), removed_count: 0, changed, activation, file: dir.join(file),
        };
        outcome.rollback().unwrap();
        assert_eq!(fs::read_to_string(&toc).unwrap(), legacy);
        let unowned = "## X-MarketLens-Product: forever\nData.lua\n";
        fs::write(&toc, unowned).unwrap();
        assert!(publish(&dir, 120107, "MarketLensRetailData={}").is_err());
        assert_eq!(fs::read_to_string(&toc).unwrap(), unowned);
        fs::remove_dir_all(&root).unwrap();
    }
}
