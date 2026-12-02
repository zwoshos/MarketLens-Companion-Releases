use crate::{
    constants::{DATA_ADDON_FOLDER, FALLBACK_DATA_SCHEMA, MAX_SUPPORTED_SCHEMA, MIN_SUPPORTED_SCHEMA},
    model::DetectedRealm,
};
use regex::Regex;
use std::{collections::BTreeMap, env, fs, path::{Path, PathBuf}, process::Command};

pub fn normalize_wow_path(input: &str) -> Result<PathBuf, String> {
    let raw = PathBuf::from(input.trim().trim_matches('"'));
    let mut candidates = Vec::new();
    candidates.push(raw.clone());
    candidates.push(raw.join("_retail_"));

    // Be forgiving when the user selected Interface, AddOns, MarketLens_Data or
    // another folder below _retail_. Walk a few parents and accept the first
    // directory that actually contains Wow.exe + Interface.
    for ancestor in raw.ancestors().take(6).skip(1) {
        candidates.push(ancestor.to_path_buf());
    }

    for candidate in candidates {
        if is_valid_retail_path(&candidate) {
            let resolved = canonical_or_original(candidate);
            if is_valid_retail_path(&resolved) { return Ok(resolved); }
        }
    }

    Err("Kein gültiger World-of-Warcraft-Retail-Ordner gefunden. Erwartet wird der Ordner _retail_ mit Wow.exe.".to_string())
}

pub fn is_valid_retail_path(path: &Path) -> bool {
    if !path.is_dir() || !path.file_name().and_then(|v|v.to_str()).is_some_and(|v|v.eq_ignore_ascii_case("_retail_")) {
        return false;
    }

    let wow_exe = path.join("Wow.exe");
    let interface_dir = path.join("Interface");
    wow_exe.is_file() && interface_dir.is_dir()
}

pub fn data_addon_dir(retail_path: &Path) -> PathBuf {
    retail_path.join("Interface").join("AddOns").join(DATA_ADDON_FOLDER)
}


pub fn checked_data_addon_dir(retail_path: &Path) -> Result<PathBuf, String> {
    if !is_valid_retail_path(retail_path) { return Err("Invalid Retail installation".into()); }
    let root = retail_path.canonicalize().map_err(|e| e.to_string())?;
    if !is_valid_retail_path(&root) { return Err("Redirected Retail installation".into()); }
    let mut target = root.clone();
    for component in ["Interface", "AddOns", DATA_ADDON_FOLDER] {
        target.push(component);
        if target.exists() && target.canonicalize().map_err(|e| e.to_string())? != target {
            return Err("Refusing redirected data addon directory".into());
        }
    }
    Ok(target)
}


/// Select the newest dataset schema that both the installed MarketLens addon and
/// this Companion can understand. Existing MarketLens versions declare schema 1
/// in Core.lua; newer releases can additionally declare the supported data
/// schema in their TOC. Missing/unknown addon metadata deliberately falls back
/// to schema 1 so updating the Companion before the addon can never replace a
/// working v1 MarketLens_Data installation with unreadable v2 data.
pub fn preferred_data_schema(retail_path: &Path) -> u32 {
    detected_marketlens_schema(retail_path)
        .unwrap_or(FALLBACK_DATA_SCHEMA)
        .clamp(MIN_SUPPORTED_SCHEMA, MAX_SUPPORTED_SCHEMA)
}

fn detected_marketlens_schema(retail_path: &Path) -> Option<u32> {
    let addon_dir = retail_path.join("Interface").join("AddOns").join("MarketLens");

    let toc = addon_dir.join("MarketLens.toc");
    if let Ok(content) = fs::read_to_string(toc) {
        for line in content.lines() {
            let trimmed = line.trim();
            for prefix in ["## X-MarketLens-Data-Schema:", "## X-MarketLens-Schema:"] {
                if let Some(value) = trimmed.strip_prefix(prefix) {
                    if let Ok(schema) = value.trim().parse::<u32>() {
                        if schema > 0 {
                            return Some(schema);
                        }
                    }
                }
            }
        }
    }

    let core = addon_dir.join("Core.lua");
    if let Ok(content) = fs::read_to_string(core) {
        if let Ok(pattern) = Regex::new(r"(?m)\bSUPPORTED_SCHEMA\s*=\s*(\d+)") {
            if let Some(capture) = pattern.captures(&content) {
                if let Some(schema) = capture.get(1).and_then(|value| value.as_str().parse::<u32>().ok()) {
                    if schema > 0 {
                        return Some(schema);
                    }
                }
            }
        }
    }

    None
}

pub(crate) fn installation_candidates() -> Vec<PathBuf> {
    registry_candidates().into_iter().chain(common_candidates()).collect()
}

pub fn detect_wow_paths() -> Vec<PathBuf> {
    let mut found = BTreeMap::<String, PathBuf>::new();

    for candidate in installation_candidates() {
        if let Ok(normalized) = normalize_wow_path(&candidate.to_string_lossy()) {
            found.insert(normalized.to_string_lossy().to_ascii_lowercase(), normalized);
        }
    }

    found.into_values().collect()
}

pub fn is_wow_running() -> bool {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::{
            Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
            System::Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
                TH32CS_SNAPPROCESS,
            },
        };

        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snapshot == INVALID_HANDLE_VALUE {
                return false;
            }

            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut found = false;
            let mut has_entry = Process32FirstW(snapshot, &mut entry) != 0;

            while has_entry {
                let end = entry
                    .szExeFile
                    .iter()
                    .position(|character| *character == 0)
                    .unwrap_or(entry.szExeFile.len());
                let executable = String::from_utf16_lossy(&entry.szExeFile[..end]);
                if executable.eq_ignore_ascii_case("Wow.exe") || executable.eq_ignore_ascii_case("WowForever.exe") {
                    found = true;
                    break;
                }
                has_entry = Process32NextW(snapshot, &mut entry) != 0;
            }

            let _ = CloseHandle(snapshot);
            return found;
        }
    }

    #[cfg(not(target_os = "windows"))]
    false
}

pub fn detect_saved_realms(retail_path: &Path) -> Result<Vec<DetectedRealm>, String> {
    let account_root = retail_path.join("WTF").join("Account");
    if !account_root.is_dir() {
        return Ok(Vec::new());
    }

    let numeric_entry = Regex::new(r#"\[(\d+)\]\s*=\s*[\"']([^\"']+)[\"']"#)
        .map_err(|error| error.to_string())?;
    let named_entry = Regex::new(r#"(?:name|realmName)\s*=\s*[\"']([^\"']+)[\"']"#)
        .map_err(|error| error.to_string())?;

    let mut realms = BTreeMap::<String, DetectedRealm>::new();
    let accounts = fs::read_dir(&account_root)
        .map_err(|error| format!("WTF/Account konnte nicht gelesen werden: {error}"))?;

    for account in accounts.flatten() {
        let saved = account.path().join("SavedVariables").join("MarketLens.lua");
        if !saved.is_file() {
            continue;
        }
        let Ok(content) = fs::read_to_string(&saved) else {
            continue;
        };

        for capture in numeric_entry.captures_iter(&content) {
            let id = capture.get(1).and_then(|value| value.as_str().parse::<u64>().ok());
            let name = capture.get(2).map(|value| value.as_str().trim().to_string()).unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            realms.entry(name.to_ascii_lowercase()).or_insert(DetectedRealm { id, name });
        }

        for capture in named_entry.captures_iter(&content) {
            let name = capture.get(1).map(|value| value.as_str().trim().to_string()).unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            realms.entry(name.to_ascii_lowercase()).or_insert(DetectedRealm { id: None, name });
        }
    }

    Ok(realms.into_values().collect())
}

pub fn read_interface_version(retail_path: &Path) -> String {
    let toc = retail_path.join("Interface").join("AddOns").join("MarketLens").join("MarketLens.toc");
    let Ok(content) = fs::read_to_string(toc) else {
        return crate::constants::FALLBACK_WOW_INTERFACE.to_string();
    };

    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(value) = trimmed.strip_prefix("## Interface:") {
            let first = value.split(',').next().unwrap_or_default().trim();
            if !first.is_empty() && first.chars().all(|character| character.is_ascii_digit()) {
                return first.to_string();
            }
        }
    }

    crate::constants::FALLBACK_WOW_INTERFACE.to_string()
}

fn common_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();

    for variable in ["ProgramFiles(x86)", "ProgramFiles", "PROGRAMFILES", "PROGRAMFILES(X86)"] {
        if let Ok(base) = env::var(variable) {
            candidates.push(PathBuf::from(base).join("World of Warcraft").join("_retail_"));
        }
    }

    #[cfg(target_os = "windows")]
    {
        for drive in ['C', 'D', 'E', 'F', 'G', 'H'] {
            candidates.push(PathBuf::from(format!("{drive}:\\World of Warcraft\\_retail_")));
            candidates.push(PathBuf::from(format!("{drive}:\\Games\\World of Warcraft\\_retail_")));
        }
    }

    candidates
}

fn registry_candidates() -> Vec<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let keys = [
            r"HKLM\SOFTWARE\WOW6432Node\Blizzard Entertainment\World of Warcraft",
            r"HKLM\SOFTWARE\Blizzard Entertainment\World of Warcraft",
            r"HKCU\SOFTWARE\Blizzard Entertainment\World of Warcraft",
        ];
        let mut result = Vec::new();
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        for key in keys {
            let Ok(output) = Command::new("reg")
                .args(["query", key, "/v", "InstallPath"])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
            else {
                continue;
            };
            let text = String::from_utf8_lossy(&output.stdout);
            for line in text.lines() {
                if !line.contains("REG_SZ") {
                    continue;
                }
                if let Some((_, value)) = line.split_once("REG_SZ") {
                    let value = value.trim();
                    if !value.is_empty() {
                        result.push(PathBuf::from(value));
                    }
                }
            }
        }
        return result;
    }

    #[cfg(not(target_os = "windows"))]
    Vec::new()
}

// Windows shell and folder pickers expect conventional DOS or UNC paths.
// Filesystem safety checks continue to use canonical paths.
#[cfg(target_os = "windows")]
pub(crate) fn shell_path(path: PathBuf) -> PathBuf {
    if let Some(value) = path.to_str() {
        if let Some(rest) = value.strip_prefix(r"\\?\") {
            if let Some(unc) = rest.get(..4).filter(|prefix| prefix.eq_ignore_ascii_case(r"UNC\")) {
                return PathBuf::from(format!(r"\\{}", &rest[unc.len()..]));
            }
            let bytes = rest.as_bytes();
            if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\' {
                return PathBuf::from(rest);
            }
        }
    }
    path
}

fn canonical_or_original(path: PathBuf) -> PathBuf {
    let canonical = fs::canonicalize(&path).unwrap_or(path);
    #[cfg(target_os = "windows")]
    { shell_path(canonical) }
    #[cfg(not(target_os = "windows"))]
    { canonical }
}


#[cfg(test)]
mod schema_tests {
    use super::*;

    fn test_retail() -> PathBuf {
        let path = std::env::temp_dir().join(format!("marketlens-companion-schema-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(path.join("Interface/AddOns/MarketLens")).unwrap();
        path
    }

    #[test]
    fn schema_defaults_to_v1_without_addon_declaration() {
        let retail = test_retail();
        assert_eq!(preferred_data_schema(&retail), 1);
        let _ = fs::remove_dir_all(retail);
    }

    #[test]
    fn schema_is_detected_from_existing_core_lua() {
        let retail = test_retail();
        fs::write(
            retail.join("Interface/AddOns/MarketLens/Core.lua"),
            "local _, ns = ...\nns.SUPPORTED_SCHEMA = 2\n",
        )
        .unwrap();
        assert_eq!(preferred_data_schema(&retail), 2);
        let _ = fs::remove_dir_all(retail);
    }

    #[test]
    fn toc_schema_takes_precedence_and_is_clamped_to_companion_maximum() {
        let retail = test_retail();
        fs::write(
            retail.join("Interface/AddOns/MarketLens/MarketLens.toc"),
            "## Interface: 120100\n## X-MarketLens-Data-Schema: 99\n",
        )
        .unwrap();
        fs::write(
            retail.join("Interface/AddOns/MarketLens/Core.lua"),
            "ns.SUPPORTED_SCHEMA = 1\n",
        )
        .unwrap();
        assert_eq!(preferred_data_schema(&retail), MAX_SUPPORTED_SCHEMA);
        let _ = fs::remove_dir_all(retail);
    }
}
