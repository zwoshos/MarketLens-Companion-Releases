pub const API_BASE_URL: &str = "https://marketlens.wow-codex.de";
pub const EMBEDDED_PUBLIC_KEY_B64: &str = "da39OFwwlFB+N7j8pgXL8MiPLkL9HX2yAoM4I1z9HUo=";
pub const MIN_SUPPORTED_SCHEMA: u32 = 1;
pub const MAX_SUPPORTED_SCHEMA: u32 = 2;
pub const FALLBACK_DATA_SCHEMA: u32 = 1;
pub const USER_AGENT: &str = concat!("MarketLens-Companion/", env!("CARGO_PKG_VERSION"));
pub const DATA_ADDON_FOLDER: &str = "MarketLens_Data";
pub const FALLBACK_WOW_INTERFACE: &str = "120100";
pub const MAX_API_JSON_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_COMPRESSED_DATASET_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_UNCOMPRESSED_DATASET_BYTES: u64 = 128 * 1024 * 1024;

pub fn schema_supported(schema: u32) -> bool {
    (MIN_SUPPORTED_SCHEMA..=MAX_SUPPORTED_SCHEMA).contains(&schema)
}
