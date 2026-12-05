//! Presentation metadata for the generated data-only addon.
use std::{fs, path::Path};
use regex::Regex;

pub const FALLBACK_ICON: &str = r"Interface\AddOns\MarketLens_Data\MarketLensIcon";
pub const ICON_FILE: &str = "MarketLensIcon.tga";
pub const ICON_BYTES: &[u8] = include_bytes!("../icons/MarketLensIcon.tga");
const MODULES: &[(&str, &str)] = &[
    ("MarketLens_Analytics", "Analytics"), ("MarketLens_Buyer", "Buyer"),
    ("MarketLens_Deals", "Deals"), ("MarketLens_Scanner", "Scanner"),
    ("MarketLens_Crafting", "Crafting"), ("MarketLens_Watchlist", "Watchlist"),
    ("MarketLens_Inventory", "Inventory"), ("MarketLens_Auctions", "Auctions"),
    ("MarketLens_Sales", "Sales"), ("MarketLens_Seller", "Seller"),
    ("MarketLens", ""),
];

#[derive(Debug)]
pub struct Branding { pub title: String, pub icon: String }
impl Branding {
    pub fn toc_lines(&self) -> String {
        format!("## Title: {}\n## IconTexture: {}\n", self.title, self.icon)
    }

    pub fn fallback_icon_is_current(&self, directory: &Path) -> bool {
        let icon = directory.join(ICON_FILE);
        match fs::symlink_metadata(&icon) {
            Ok(metadata) if !metadata.is_file() => false,
            _ if self.icon != FALLBACK_ICON => true,
            _ => fs::read(icon).ok().as_deref() == Some(ICON_BYTES),
        }
    }
}
fn field<'a>(toc: &'a str, name: &str) -> Option<&'a str> {
    toc.lines().find_map(|line| {
        let (key, value) = line.trim_start_matches('\u{feff}').strip_prefix("## ")?.split_once(':')?;
        let value = value.trim();
        (key.trim().eq_ignore_ascii_case(name) && !value.is_empty() && value.len() <= 512 && !value.chars().any(char::is_control)).then_some(value)
    })
}
fn module_title(toc: &str, suffix: &str, colors: &Regex) -> Option<String> {
    let title = field(toc, "Title")?;
    let plain = colors.replace_all(title, "");
    if suffix.is_empty() || (plain.as_ref() != format!("MarketLens - {suffix}").as_str() && plain.as_ref() != format!("MarketLens {suffix}").as_str()) { return None; }
    let pos = title.rfind(suffix)?;
    // Replace only the module label, retaining the installed addon title's color escapes.
    let mut result = title.to_owned();
    result.replace_range(pos..pos + suffix.len(), "Data");
    Some(result)
}
fn valid_icon(value: &str) -> bool {
    value.parse::<u32>().is_ok_and(|id| id > 0) ||
        (value.replace('/', "\\").to_ascii_lowercase().starts_with("interface\\") && !value.contains("..") &&
         value.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '\\' | '/' | '_' | '-' | '.' | ' ')))
}
pub fn read(addons: &Path) -> Branding {
    let colors = Regex::new(r"(?i)\|c[0-9a-f]{8}|\|r").expect("valid color expression");
    let mut title = None;
    let mut icon = None;
    for &(folder, suffix) in MODULES {
        for filename in [format!("{folder}.toc"), format!("{folder}_Mainline.toc"), format!("{folder}_Forever.toc")] {
            let path = addons.join(folder).join(filename);
            if !fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= 65536) { continue; }
            let Ok(toc) = fs::read_to_string(path) else { continue; };
            let candidate = module_title(&toc, suffix, &colors);
            let core = suffix.is_empty() && field(&toc, "Title").is_some_and(|t| colors.replace_all(t, "") == "MarketLens");
            if candidate.is_none() && !core { continue; }
            if title.is_none() { title = candidate; }
            if icon.is_none() { icon = field(&toc, "IconTexture").filter(|v| valid_icon(v)).map(str::to_owned); }
            if title.is_some() && icon.is_some() { break; }
        }
        if title.is_some() && icon.is_some() { break; }
    }
    Branding { title: title.unwrap_or_else(|| "MarketLens - Data".into()), icon: icon.unwrap_or_else(|| FALLBACK_ICON.into()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn copies_color_and_preserves_module_separator() {
        let colors = Regex::new(r"(?i)\|c[0-9a-f]{8}|\|r").unwrap();
        assert_eq!(module_title("## Title: |cffFFD100MarketLens|r - |cffffff00Analytics|r", "Analytics", &colors).unwrap(), "|cffFFD100MarketLens|r - |cffffff00Data|r");
        assert_eq!(module_title("## Title: MarketLens - Analytics", "Analytics", &colors).unwrap(), "MarketLens - Data");
        assert!(module_title("## Title: Other Analytics", "Analytics", &colors).is_none());
    }
    #[test] fn validates_icon_metadata() {
        assert!(valid_icon(r"Interface\AddOns\MarketLens\Media\Icon"));
        assert!(valid_icon("135235"));
        assert!(!valid_icon(r"Interface\..\other"));
    }
    #[test] fn fallback_works_without_main_addon() {
        let b = read(Path::new("nonexistent-marketlens-addons"));
        assert_eq!(b.title, "MarketLens - Data");
        assert_eq!(b.icon, FALLBACK_ICON);
    }
}
