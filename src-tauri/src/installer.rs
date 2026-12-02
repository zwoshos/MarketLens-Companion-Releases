use crate::{
    addon_branding,
    constants::{schema_supported, MAX_UNCOMPRESSED_DATASET_BYTES},
    model::{DatasetDescriptor, InstalledDataset, Manifest, Settings},
    wow,
};
use flate2::read::GzDecoder;
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, Cursor, Read, Write},
    path::{Path, PathBuf},
};
use sha2::{Digest, Sha256};
use uuid::Uuid;

pub struct InstallOutcome {
    pub installed: HashMap<String, InstalledDataset>,
    pub removed_count: usize,
    pub installed_path: PathBuf,
}

pub fn select_descriptors(manifest: &Manifest, settings: &Settings) -> Result<Vec<DatasetDescriptor>, String> {
    if manifest.region != settings.region {
        return Err(format!(
            "Manifest-Region {} stimmt nicht mit der ausgewählten Region {} überein.",
            manifest.region, settings.region
        ));
    }

    if !schema_supported(manifest.schema) {
        return Err(format!("Manifest verwendet das nicht unterstützte Schema {}.", manifest.schema));
    }

    let wanted_features: HashSet<&str> = [
        settings.features.current.then_some("current"),
        settings.features.history.then_some("history"),
    ]
    .into_iter()
    .flatten()
    .collect();

    let selected_realms: HashSet<u64> = settings.selected_realms.iter().copied().collect();
    let commodity_prefix = format!("{}-commodities-", settings.region);
    let realm_prefix = format!("{}-cr-", settings.region);
    let mut result = Vec::new();

    for descriptor in &manifest.datasets {
        if descriptor.schema != manifest.schema {
            return Err(format!(
                "Dataset {} verwendet Schema {}, das Manifest jedoch Schema {}.",
                descriptor.id, descriptor.schema, manifest.schema
            ));
        }
        if !wanted_features.contains(descriptor.feature.as_str()) {
            continue;
        }

        let include = if descriptor.id.starts_with(&commodity_prefix) {
            settings.include_commodities
        } else if descriptor.id.starts_with(&realm_prefix) {
            dataset_realm_id(&descriptor.id, &settings.region)
                .is_some_and(|realm_id| selected_realms.contains(&realm_id))
        } else {
            false
        };

        if include {
            result.push(descriptor.clone());
        }
    }

    result.sort_by(|left, right| dataset_sort_key(left).cmp(&dataset_sort_key(right)));
    ensure_expected_datasets(&result, settings)?;
    Ok(result)
}

pub fn is_reusable(settings: &Settings, descriptor: &DatasetDescriptor, addon_dir: &Path) -> bool {
    settings.installed.get(&descriptor.id).is_some_and(|installed| {
        installed.version == descriptor.version
            && installed.remote_sha256.eq_ignore_ascii_case(&descriptor.sha256)
            && addon_dir.join(&installed.local_file).is_file()
    })
}

pub fn installation_healthy(settings: &Settings, addon_dir: &Path, desired: &[DatasetDescriptor], expected_schema: u32) -> bool {
    let toc_path = addon_dir.join("MarketLens_Data.toc");
    let Ok(toc) = fs::read_to_string(&toc_path) else {
        return false;
    };
    let Some(addons) = addon_dir.parent() else { return false; };
    let branding = addon_branding::read(addons);
    if !branding.matches_toc(&toc) || (branding.icon == addon_branding::FALLBACK_ICON &&
        fs::read(addon_dir.join(addon_branding::ICON_FILE)).ok().as_deref() != Some(addon_branding::ICON_BYTES)) {
        return false;
    }
    let desired_ids: HashSet<&str> = desired.iter().map(|descriptor| descriptor.id.as_str()).collect();
    let installed_ids: HashSet<&str> = settings.installed.keys().map(String::as_str).collect();
    if desired_ids != installed_ids {
        return false;
    }
    if !toc.lines().any(|line| line.trim() == format!("## X-MarketLens-Schema: {expected_schema}")) {
        return false;
    }

    let toc_files: HashSet<&str> = toc
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("##"))
        .collect();
    let Some(&metadata) = toc_files.iter().find(|line| line.starts_with("Metadata_") && line.ends_with(".lua")) else {
        return false;
    };
    if !addon_dir.join(metadata).is_file() {
        return false;
    }

    desired.iter().all(|descriptor| {
        is_reusable(settings, descriptor, addon_dir)
            && settings.installed.get(&descriptor.id).is_some_and(|entry| toc_files.contains(entry.local_file.as_str()))
    })
}

pub fn create_staging_dir(addon_dir: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(addon_dir)
        .map_err(|error| format!("MarketLens_Data-Ordner konnte nicht erstellt werden: {error}"))?;
    let staging = addon_dir.join(format!(".update-{}", Uuid::new_v4()));
    fs::create_dir(&staging)
        .map_err(|error| format!("Temporärer Update-Ordner konnte nicht erstellt werden: {error}"))?;
    Ok(staging)
}

pub fn stage_dataset(staging_dir: &Path, descriptor: &DatasetDescriptor, compressed: &[u8]) -> Result<PathBuf, String> {
    let filename = local_filename(descriptor);
    let target = staging_dir.join(&filename);
    let mut decoder = GzDecoder::new(Cursor::new(compressed));
    let mut limited = (&mut decoder).take(MAX_UNCOMPRESSED_DATASET_BYTES + 1);
    let mut file = fs::File::create(&target)
        .map_err(|error| format!("Dataset {} konnte nicht temporär angelegt werden: {error}", descriptor.id))?;
    let written = io::copy(&mut limited, &mut file)
        .map_err(|error| format!("Dataset {} konnte nicht entpackt werden: {error}", descriptor.id))?;
    if written > MAX_UNCOMPRESSED_DATASET_BYTES {
        let _ = fs::remove_file(&target);
        return Err(format!("Entpacktes Dataset {} überschreitet das Sicherheitslimit.", descriptor.id));
    }
    file.sync_all()
        .map_err(|error| format!("Dataset {} konnte nicht synchronisiert werden: {error}", descriptor.id))?;
    Ok(target)
}

pub fn commit(
    retail_path: &Path,
    settings: &Settings,
    manifest: &Manifest,
    descriptors: &[DatasetDescriptor],
    staged: &HashMap<String, PathBuf>,
) -> Result<InstallOutcome, String> {
    let addon_dir = wow::checked_data_addon_dir(retail_path)?;
    fs::create_dir_all(&addon_dir)
        .map_err(|error| format!("MarketLens_Data-Ordner konnte nicht erstellt werden: {error}"))?;

    let mut installed = HashMap::new();
    let mut active_files = HashSet::new();

    for descriptor in descriptors {
        let local_file = if let Some(staged_path) = staged.get(&descriptor.id) {
            let filename = local_filename(descriptor);
            let final_path = addon_dir.join(&filename);
            replace_file_atomic(staged_path, &final_path)
                .map_err(|error| format!("Dataset {} konnte nicht atomar aktiviert werden: {error}", descriptor.id))?;
            filename
        } else {
            let existing = settings.installed.get(&descriptor.id)
                .ok_or_else(|| format!("Dataset {} wurde weder heruntergeladen noch lokal gefunden.", descriptor.id))?;
            if !addon_dir.join(&existing.local_file).is_file() {
                return Err(format!("Lokale Dataset-Datei {} fehlt.", existing.local_file));
            }
            existing.local_file.clone()
        };

        active_files.insert(local_file.clone());
        installed.insert(
            descriptor.id.clone(),
            InstalledDataset {
                id: descriptor.id.clone(),
                version: descriptor.version,
                feature: descriptor.feature.clone(),
                remote_sha256: descriptor.sha256.clone(),
                local_file,
                source_updated_at: descriptor.source_updated_at,
                item_count: descriptor.item_count,
            },
        );
    }

    let metadata_file = metadata_filename(manifest, descriptors);
    let metadata_staged = addon_dir.join(format!(".{metadata_file}.tmp"));
    write_metadata(&metadata_staged, settings, manifest, descriptors)?;
    let metadata_final = addon_dir.join(&metadata_file);
    replace_file_atomic(&metadata_staged, &metadata_final)
        .map_err(|error| format!("Metadata-Datei konnte nicht atomar aktiviert werden: {error}"))?;
    active_files.insert(metadata_file.clone());

    let interface_version = wow::read_interface_version(retail_path);
    let branding = addon_branding::read(addon_dir.parent().ok_or("Invalid AddOns directory")?);
    if branding.icon == addon_branding::FALLBACK_ICON {
        let icon = addon_dir.join(addon_branding::ICON_FILE);
        if fs::symlink_metadata(&icon).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err("Refusing redirected icon file".into());
        }
        if fs::read(&icon).ok().as_deref() != Some(addon_branding::ICON_BYTES) {
            let tmp = addon_dir.join(format!(".marketlens-{}.tmp", Uuid::new_v4()));
            let result = (|| -> io::Result<()> {
                let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
                file.write_all(addon_branding::ICON_BYTES)?;
                file.sync_all()?;
                drop(file);
                replace_file_atomic(&tmp, &icon)
            })();
            if result.is_err() { let _ = fs::remove_file(&tmp); }
            result.map_err(|error| format!("Addon icon could not be installed: {error}"))?;
        }
    }
    let toc_contents = build_toc(&interface_version, manifest, &metadata_file, descriptors, &installed, &branding);
    activate_toc(&addon_dir, &toc_contents)?;

    let removed_count = settings
        .installed
        .keys()
        .filter(|id| !installed.contains_key(*id))
        .count();
    cleanup_generated_files(&addon_dir, &active_files)?;

    Ok(InstallOutcome {
        installed,
        removed_count,
        installed_path: addon_dir,
    })
}

pub fn cleanup_staging(path: &Path) {
    if path.is_dir() {
        let _ = fs::remove_dir_all(path);
    }
}

pub fn local_filename(descriptor: &DatasetDescriptor) -> String {
    let safe_id: String = descriptor
        .id
        .chars()
        .map(|character| if character.is_ascii_alphanumeric() || character == '-' || character == '_' { character } else { '_' })
        .collect();
    let hash = descriptor.sha256.get(..10).unwrap_or(&descriptor.sha256);
    format!("ML_{safe_id}_v{}_{}.lua", descriptor.version, hash.to_ascii_lowercase())
}

fn ensure_expected_datasets(descriptors: &[DatasetDescriptor], settings: &Settings) -> Result<(), String> {
    let features = [
        settings.features.current.then_some("current"),
        settings.features.history.then_some("history"),
    ];

    if settings.include_commodities {
        for feature in features.iter().flatten() {
            let found = descriptors.iter().any(|descriptor| {
                descriptor.feature == *feature
                    && descriptor.id.starts_with(&format!("{}-commodities-", settings.region))
            });
            if !found {
                return Err(format!(
                    "Das angeforderte {}-Commodities-Dataset ({feature}) ist derzeit nicht verfügbar.",
                    settings.region.to_ascii_uppercase()
                ));
            }
        }
    }

    for realm_id in &settings.selected_realms {
        for feature in features.iter().flatten() {
            let found = descriptors.iter().any(|descriptor| {
                descriptor.feature == *feature
                    && dataset_realm_id(&descriptor.id, &settings.region) == Some(*realm_id)
            });
            if !found {
                return Err(format!(
                    "Das angeforderte Connected-Realm-Dataset {}-cr-{} ({feature}) ist derzeit nicht verfügbar.",
                    settings.region, realm_id
                ));
            }
        }
    }

    if descriptors.is_empty() {
        return Err("Es wurden keine Datasets ausgewählt.".to_string());
    }
    Ok(())
}

fn dataset_realm_id(dataset_id: &str, region: &str) -> Option<u64> {
    let prefix = format!("{region}-cr-");
    let rest = dataset_id.strip_prefix(&prefix)?;
    rest.split('-').next()?.parse().ok()
}

fn dataset_sort_key(descriptor: &DatasetDescriptor) -> (u8, String, u8) {
    let source_order = if descriptor.id.contains("-commodities-") { 0 } else { 1 };
    let feature_order = if descriptor.feature == "current" { 0 } else { 1 };
    (source_order, descriptor.id.clone(), feature_order)
}


fn metadata_filename(manifest: &Manifest, descriptors: &[DatasetDescriptor]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(manifest.region.as_bytes());
    hasher.update(manifest.generated_at.to_le_bytes());
    for descriptor in descriptors {
        hasher.update(descriptor.id.as_bytes());
        hasher.update(descriptor.version.to_le_bytes());
        hasher.update(descriptor.sha256.as_bytes());
    }
    let digest = hasher.finalize();
    let suffix = digest[..5].iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    format!("Metadata_{}_{}.lua", manifest.generated_at.max(1), suffix)
}

fn write_metadata(path: &Path, settings: &Settings, manifest: &Manifest, descriptors: &[DatasetDescriptor]) -> Result<(), String> {
    let installed_at = chrono::Utc::now().timestamp();
    let source_updated_at = descriptors.iter().map(|descriptor| descriptor.source_updated_at).max().unwrap_or(0);
    let mut lua = String::new();
    lua.push_str("-- Generated by MarketLens Companion. Do not edit.\n");
    lua.push_str("MarketLensData = MarketLensData or {}\n");
    lua.push_str("MarketLensData.Companion = {\n");
    lua.push_str(&format!("  schema = {},\n", manifest.schema));
    lua.push_str(&format!("  generatedAt = {},\n", manifest.generated_at));
    lua.push_str(&format!("  installedAt = {},\n", installed_at));
    lua.push_str(&format!("  sourceUpdatedAt = {},\n", source_updated_at));
    lua.push_str(&format!("  region = {},\n", lua_quote(&settings.region)));
    lua.push_str("  datasets = {\n");
    for descriptor in descriptors {
        lua.push_str(&format!(
            "    [{}] = {{ version = {}, feature = {}, sourceUpdatedAt = {}, itemCount = {} }},\n",
            lua_quote(&descriptor.id),
            descriptor.version,
            lua_quote(&descriptor.feature),
            descriptor.source_updated_at,
            descriptor.item_count,
        ));
    }
    lua.push_str("  }\n}\n");

    let mut file = fs::File::create(path).map_err(|error| format!("Metadata-Datei konnte nicht erstellt werden: {error}"))?;
    file.write_all(lua.as_bytes()).map_err(|error| format!("Metadata-Datei konnte nicht geschrieben werden: {error}"))?;
    file.sync_all().map_err(|error| format!("Metadata-Datei konnte nicht synchronisiert werden: {error}"))?;
    Ok(())
}

fn build_toc(
    interface_version: &str,
    manifest: &Manifest,
    metadata_file: &str,
    descriptors: &[DatasetDescriptor],
    installed: &HashMap<String, InstalledDataset>,
    branding: &addon_branding::Branding,
) -> String {
    let mut toc = String::new();
    toc.push_str(&format!("## Interface: {interface_version}\n"));
    toc.push_str(&branding.toc_lines());
    toc.push_str("## Notes: Market data generated by MarketLens and installed by MarketLens Companion.\n");
    toc.push_str("## Author: MarketLens\n");
    toc.push_str(&format!("## Version: {}\n", manifest.generated_at));
    toc.push_str(&format!("## X-MarketLens-Schema: {}\n", manifest.schema));
    toc.push_str(&format!("## X-MarketLens-Region: {}\n", manifest.region));
    toc.push_str("\n");
    toc.push_str(metadata_file);
    toc.push('\n');
    for descriptor in descriptors {
        if let Some(entry) = installed.get(&descriptor.id) {
            toc.push_str(&entry.local_file);
            toc.push('\n');
        }
    }
    toc
}

fn activate_toc(addon_dir: &Path, contents: &str) -> Result<(), String> {
    let target = addon_dir.join("MarketLens_Data.toc");
    let next = addon_dir.join("MarketLens_Data.toc.new");

    {
        let mut file = fs::File::create(&next).map_err(|error| format!("Neue TOC-Datei konnte nicht erstellt werden: {error}"))?;
        file.write_all(contents.as_bytes()).map_err(|error| format!("Neue TOC-Datei konnte nicht geschrieben werden: {error}"))?;
        file.sync_all().map_err(|error| format!("Neue TOC-Datei konnte nicht synchronisiert werden: {error}"))?;
    }

    if let Err(error) = replace_file_atomic(&next, &target) {
        let _ = fs::remove_file(&next);
        return Err(format!("Neue TOC-Datei konnte nicht atomar aktiviert werden: {error}"));
    }

    Ok(())
}

#[cfg(target_os = "windows")]
fn replace_file_atomic(source: &Path, target: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    };

    let source_wide: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
    let target_wide: Vec<u16> = target.as_os_str().encode_wide().chain(Some(0)).collect();
    let result = unsafe {
        MoveFileExW(
            source_wide.as_ptr(),
            target_wide.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(target_os = "windows"))]
fn replace_file_atomic(source: &Path, target: &Path) -> io::Result<()> {
    fs::rename(source, target)
}

fn cleanup_generated_files(addon_dir: &Path, active_files: &HashSet<String>) -> Result<(), String> {
    let entries = fs::read_dir(addon_dir)
        .map_err(|error| format!("MarketLens_Data-Ordner konnte nicht bereinigt werden: {error}"))?;
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if path.is_dir() && name.starts_with(".update-") {
            let _ = fs::remove_dir_all(path);
            continue;
        }
        let generated = (name.starts_with("ML_") && name.ends_with(".lua"))
            || (name.starts_with("Metadata_") && name.ends_with(".lua"));
        if generated && !active_files.contains(name) {
            let _ = fs::remove_file(path);
        }
    }
    Ok(())
}

fn lua_quote(value: &str) -> String {
    let escaped = value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r");
    format!("\"{escaped}\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_filename_is_versioned_and_hash_bound() {
        let descriptor = DatasetDescriptor {
            id: "eu-cr-3686-current".to_string(),
            feature: "current".to_string(),
            schema: 1,
            version: 42,
            generated_at: 0,
            source_updated_at: 0,
            item_count: 1,
            size: 1,
            sha256: "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789".to_string(),
            format: "lua".to_string(),
            compression: "gzip".to_string(),
            url: "https://example.invalid/test.lua.gz".to_string(),
        };
        assert_eq!(local_filename(&descriptor), "ML_eu-cr-3686-current_v42_abcdef0123.lua");
    }

    #[test]
    fn schema_v2_descriptor_ids_are_selected_without_legacy_name_assumptions() {
        let descriptor = |id: &str, feature: &str| DatasetDescriptor {
            id: id.to_string(),
            feature: feature.to_string(),
            schema: 2,
            version: 42,
            generated_at: 0,
            source_updated_at: 0,
            item_count: 1,
            size: 1,
            sha256: "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789".to_string(),
            format: "lua".to_string(),
            compression: "gzip".to_string(),
            url: "https://example.invalid/marketlens-data/v2/test.lua.gz".to_string(),
        };

        let manifest = Manifest {
            schema: 2,
            region: "eu".to_string(),
            generated_at: 0,
            signature_algorithm: "Ed25519".to_string(),
            public_key: "test".to_string(),
            datasets: vec![
                descriptor("eu-commodities-v2-current", "current"),
                descriptor("eu-commodities-v2-history", "history"),
                descriptor("eu-cr-3686-v2-current", "current"),
                descriptor("eu-cr-3686-v2-history", "history"),
            ],
            signature: "test".to_string(),
        };
        let mut settings = Settings::default();
        settings.region = "eu".to_string();
        settings.include_commodities = true;
        settings.selected_realms = vec![3686];

        let selected = select_descriptors(&manifest, &settings).unwrap();
        assert_eq!(selected.len(), 4);
        assert!(selected.iter().all(|entry| entry.schema == 2));
    }
}
