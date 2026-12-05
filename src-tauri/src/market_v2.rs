use crate::{
    constants::{API_BASE_URL, MAX_API_JSON_BYTES, MAX_COMPRESSED_DATASET_BYTES, MAX_UNCOMPRESSED_DATASET_BYTES, USER_AGENT},
    model::{DatasetDescriptor, Manifest},
    security, settings,
};
use flate2::read::GzDecoder;
use reqwest::{redirect::Policy, Client, Url};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fs, io::Read, path::{Path, PathBuf}, time::Duration};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Product {
    Retail,
    Forever,
}

impl Product {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Retail => "retail",
            Self::Forever => "forever",
        }
    }

    fn accepts_region(region: &str) -> bool {
        matches!(region, "eu" | "us")
    }

    pub(crate) fn accepts_market(self, region: &str, key: &str) -> bool {
        if !Self::accepts_region(region) {
            return false;
        }
        let parts: Vec<_> = key.split(':').collect();
        match (self, parts.as_slice()) {
            (Self::Retail, [r, "commodities"]) => *r == region,
            (Self::Retail, [r, "cr", id]) => *r == region && positive_id(id),
            (Self::Forever, [r, mode, house]) => *r == region
                && matches!(*mode, "pve" | "pvp" | "rp" | "rppvp")
                && matches!(*house, "alliance" | "horde" | "blackwater"),
            _ => false,
        }
    }

    fn accepts_interface(self, number: u64) -> bool {
        match self {
            Self::Retail => (100_000..1_000_000).contains(&number),
            Self::Forever => (10_000..20_000).contains(&number),
        }
    }
}

fn positive_id(value: &str) -> bool {
    value.parse::<u32>().is_ok_and(|id| id > 0) && !value.starts_with('0') && value.bytes().all(|b| b.is_ascii_digit())
}

fn client() -> Result<Client, String> {
    Client::builder()
        .user_agent(USER_AGENT)
        .redirect(Policy::none())
        .no_gzip()
        .no_brotli()
        .no_deflate()
        .no_zstd()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| e.to_string())
}

async fn fetch(client: &Client, url: Url, limit: u64) -> Result<Vec<u8>, String> {
    let mut response = client.get(url).header("Accept-Encoding", "identity").send().await.map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("MarketLens HTTP {}", response.status()));
    }
    if response.content_length().is_some_and(|size| size > limit) {
        return Err("Response too large".into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        if bytes.len() as u64 + chunk.len() as u64 > limit {
            return Err("Response too large".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn endpoint(product: Product, region: &str, action: &str) -> Result<Url, String> {
    if !Product::accepts_region(region) {
        return Err(format!("Unsupported {} region {region}", product.name()));
    }
    let mut url = Url::parse(&format!("{API_BASE_URL}/api/marketlens/{}/v2/{action}.php", product.name()))
        .map_err(|e| e.to_string())?;
    url.query_pairs_mut().append_pair("region", region);
    Ok(url)
}

pub(crate) async fn catalog(product: Product, region: &str) -> Result<Value, String> {
    let bytes = fetch(&client()?, endpoint(product, region, "catalog")?, MAX_API_JSON_BYTES).await?;
    let payload: Value = serde_json::from_slice(&bytes).map_err(|e| format!("Invalid market catalog: {e}"))?;
    if payload["schema"] != 2 || payload["product"] != product.name()
        || payload["environment"] != "live" || payload["region"] != region
        || !payload["markets"].is_array()
    {
        return Err(format!("Invalid {} catalog identity", product.name()));
    }
    Ok(payload)
}

pub(crate) fn package_url(product: Product, region: &str, d: &DatasetDescriptor) -> Result<Url, String> {
    let url = Url::parse(&d.url).map_err(|e| e.to_string())?;
    let expected = format!("/marketlens-data/{}/v2/{region}/{}-{}.json.gz", product.name(), d.id.replace(':', "-"), d.version);
    if url.scheme() != "https" || url.host_str() != Some("marketlens.wow-codex.de")
        || url.port_or_known_default() != Some(443) || !url.username().is_empty() || url.password().is_some()
        || url.path() != expected || url.query().is_some() || url.fragment().is_some()
        || d.format != "json" || d.compression != "gzip" || d.schema != 2 || d.feature != "market"
        || d.size == 0 || d.size > MAX_COMPRESSED_DATASET_BYTES || d.version == 0
        || d.sha256.len() != 64 || !d.sha256.bytes().all(|b| b.is_ascii_hexdigit())
        || !product.accepts_market(region, &d.id)
    {
        return Err(format!("Invalid {} dataset descriptor for {}", product.name(), d.id));
    }
    Ok(url)
}

pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let parent = path.parent().ok_or("Invalid output path")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let tmp = parent.join(format!(".marketlens-{}.tmp", Uuid::new_v4()));
    let result = (|| {
        let mut file = fs::OpenOptions::new().create_new(true).write(true).open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        settings::replace_file_atomic(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.map_err(|e| e.to_string())
}

pub(crate) fn file_matches_sha256(path: &Path, expected: &str) -> bool {
    if expected.len() != 64 || !fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file()) {
        return false;
    }
    let Ok(mut file) = fs::File::open(path) else { return false; };
    let mut hash = Sha256::new();
    std::io::copy(&mut file, &mut hash).is_ok() && format!("{:x}", hash.finalize()).eq_ignore_ascii_case(expected)
}

pub(crate) struct MarketDownload {
    pub(crate) manifest: Manifest,
    pub(crate) raw_manifest: Value,
    pub(crate) interface: u64,
    pub(crate) packages: Vec<(String, Value)>,
    pub(crate) reused: usize,
    pub(crate) downloaded_bytes: u64,
    pub(crate) already_installed: bool,
    cache: PathBuf,
    used: BTreeSet<PathBuf>,
}

impl MarketDownload {
    pub(crate) fn prune_cache(&self) {
        if self.already_installed { return; }
        for entry in fs::read_dir(&self.cache).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().and_then(|part| part.to_str()) == Some("gz") && !self.used.contains(&path) {
                let _ = fs::remove_file(path);
            }
        }
    }
}

pub(crate) async fn download(
    cache: PathBuf,
    product: Product,
    region: &str,
    markets: &[String],
    is_installed: impl FnOnce(&MarketDownload) -> bool,
) -> Result<MarketDownload, String> {
    let expected: BTreeSet<_> = markets.iter().map(String::as_str).collect();
    let limit = if product == Product::Retail { 26 } else { 12 };
    if markets.is_empty() || markets.len() > limit || expected.len() != markets.len()
        || markets.iter().any(|key| !product.accepts_market(region, key))
    {
        return Err(format!("Invalid {} market selection", product.name()));
    }

    let client = client()?;
    let mut url = endpoint(product, region, "manifest")?;
    url.query_pairs_mut().append_pair("markets", &markets.join(","));
    let bytes = fetch(&client, url, MAX_API_JSON_BYTES).await?;
    let manifest = security::verify_manifest_bytes(&bytes, 2)?;
    let raw: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if raw["product"] != product.name() || raw["environment"] != "live" || manifest.region != region {
        return Err("Manifest product, environment or region mismatch".into());
    }
    let interface = raw["interface"].as_u64().filter(|n| product.accepts_interface(*n)).ok_or("Invalid client Interface")?;
    let actual: BTreeSet<_> = manifest.datasets.iter().map(|d| d.id.as_str()).collect();
    if actual != expected || actual.len() != manifest.datasets.len() {
        return Err("Manifest market selection mismatch".into());
    }
    let package_urls = manifest.datasets.iter().map(|d| package_url(product, region, d)).collect::<Result<Vec<_>, _>>()?;

    let mut result = MarketDownload {
        manifest, raw_manifest: raw, interface, packages: Vec::new(), reused: 0,
        downloaded_bytes: 0, already_installed: false, cache, used: BTreeSet::new(),
    };
    if is_installed(&result) {
        result.already_installed = true;
        result.reused = result.manifest.datasets.len();
        return Ok(result);
    }
    let mut total = 0u64;
    for (descriptor, url) in result.manifest.datasets.iter().zip(package_urls) {
        let file = result.cache.join(format!("{}.gz", descriptor.sha256));
        result.used.insert(file.clone());
        let cached = fs::symlink_metadata(&file).ok().filter(|m| m.is_file() && m.len() == descriptor.size)
            .and_then(|_| fs::read(&file).ok())
            .filter(|data| security::verify_sha256(data, &descriptor.sha256).is_ok());
        let from_cache = cached.is_some();
        let compressed = match cached {
            Some(data) => data,
            None => fetch(&client, url, descriptor.size).await?,
        };
        let (package, size) = decode(product, region, descriptor, &compressed)?;
        total += size;
        if total > MAX_UNCOMPRESSED_DATASET_BYTES * 2 {
            return Err("Uncompressed datasets too large".into());
        }
        if from_cache {
            result.reused += 1;
        } else {
            result.downloaded_bytes += compressed.len() as u64;
            atomic_write(&file, &compressed)?;
        }
        result.packages.push((descriptor.id.clone(), package));
    }
    Ok(result)
}

fn decode(product: Product, region: &str, d: &DatasetDescriptor, data: &[u8]) -> Result<(Value, u64), String> {
    if data.len() as u64 != d.size {
        return Err("Dataset size mismatch".into());
    }
    security::verify_sha256(data, &d.sha256)?;
    let mut decoded = Vec::new();
    GzDecoder::new(data).take(MAX_UNCOMPRESSED_DATASET_BYTES + 1).read_to_end(&mut decoded).map_err(|e| e.to_string())?;
    let size = decoded.len() as u64;
    if size > MAX_UNCOMPRESSED_DATASET_BYTES {
        return Err("Uncompressed dataset too large".into());
    }
    let value = serde_json::from_slice(&decoded).map_err(|e| e.to_string())?;
    validate_package(product, region, &value, d)?;
    Ok((value, size))
}

fn item_id(product: Product, key: &str) -> Option<&str> {
    if positive_id(key) {
        return Some(key);
    }
    let parts: Vec<_> = key.split(':').collect();
    match (product, parts.as_slice()) {
        (Product::Forever, ["ah", id, level, suffix])
            if positive_id(id) && positive_id(level) && suffix.parse::<i32>().is_ok() => Some(id),
        (Product::Retail, ["r1", id, fields @ ..]) if positive_id(id) && retail_level(fields).is_some() => Some(id),
        _ => None,
    }
}

fn retail_level(fields: &[&str]) -> Option<u32> {
    // All parts take effect in client item-link reconstruction, including signed
    // modifier values and suffixes. A zero level means the feed omitted it.
    let mut prior = 0;
    let mut item_level = None;
    for field in fields {
        let (kind, value) = field.split_at_checked(1)?;
        let order = match kind {
            "c" if positive_id(value) => 1,
            "p" if value.split('.').count() == 4 && value.split('.').all(|v| v.parse::<u32>().is_ok()) => 2,
            "b" if value.split('.').all(positive_id) => 3,
            "m" if value.split('.').all(|m| m.split_once('=').is_some_and(|(t,v)| positive_id(t) && v.parse::<i64>().is_ok())) => 4,
            "l" => {
                item_level = Some(value.parse::<u32>().ok()?);
                5
            }
            "s" if value.parse::<i32>().is_ok() => 6,
            _ => return None,
        };
        if order <= prior {
            return None;
        }
        prior = order;
    }
    item_level
}

fn validate_quote(value: &Value, history: bool) -> Result<(), String> {
    let row = value.as_array().ok_or("Invalid quote")?;
    let positive = |value: &Value| value.as_u64().is_some_and(|n| n > 0);
    if history {
        if row.len() != 3 || row.iter().any(|v| !v.is_null() && !positive(v)) {
            return Err("Invalid history".into());
        }
    } else if row.len() != 6 || !positive(&row[0]) || !positive(&row[1])
        || row[2].as_u64().is_none() || row[3].as_u64().is_none()
        || (!row[4].is_null() && !positive(&row[4])) || !row[5].is_object()
    {
        return Err("Invalid current quote".into());
    }
    Ok(())
}

pub(crate) fn validate_package(product: Product, region: &str, value: &Value, d: &DatasetDescriptor) -> Result<(), String> {
    let meta = &value["meta"];
    if value["schema"] != 2 || value["product"] != product.name() || value["environment"] != "live"
        || value["market"].as_str() != Some(d.id.as_str())
        || (product == Product::Retail && value["region"] != region)
        || meta["sourceUpdatedAt"].as_i64() != Some(d.source_updated_at)
        || meta["generatedAt"].as_i64() != Some(d.generated_at)
        || meta["complete"] != true
        || d.source_updated_at <= 0 || d.source_updated_at > chrono::Utc::now().timestamp() + 300
    {
        return Err(format!("{} package identity or timestamp mismatch", product.name()));
    }
    let items = value["items"].as_object().ok_or("Invalid item metadata")?;
    let current = value["current"].as_object().ok_or("Invalid current prices")?;
    let history = value["history"].as_object().ok_or("Invalid rolling history")?;
    if current.len() as u64 != d.item_count {
        return Err("Item count mismatch".into());
    }
    for (id, metadata) in items {
        if !positive_id(id) || metadata["fungible"].as_bool().is_none() {
            return Err("Invalid item metadata".into());
        }
    }
    for (key, quote) in current {
        let id = item_id(product, key).ok_or("Invalid current item key")?;
        if !items.contains_key(id) {
            return Err("Missing item metadata".into());
        }
        validate_quote(quote, false)?;
    }
    for (key, quote) in history {
        if item_id(product, key).is_none() {
            return Err("Invalid history key".into());
        }
        validate_quote(quote, true)?;
    }
    if product == Product::Retail {
        let commodity = d.id == "eu:commodities";
        let variants = value["variants"].as_object().ok_or("Invalid Retail variants")?;
        if current.keys().ne(history.keys()) || (commodity && !variants.is_empty())
            || (!commodity && variants.keys().ne(current.keys()))
            || items.values().any(|item| item["fungible"] != commodity)
        {
            return Err("Incomplete Retail identity metadata".into());
        }
        for key in current.keys() {
            if commodity {
                if !positive_id(key) {
                    return Err("Unsupported commodity item identity".into());
                }
            } else {
                let mut fields = key.split(':');
                if fields.next() != Some("r1") {
                    return Err("Invalid Retail variant key".into());
                }
                let id = fields.next().and_then(|id| id.parse::<u64>().ok());
                let level = retail_level(&fields.collect::<Vec<_>>()).ok_or("Invalid Retail item level")?;
                let data = &variants[key];
                let known_level = if level == 0 { Value::Null } else { Value::from(level) };
                if data["itemID"].as_u64() != id || data.get("itemLevel") != Some(&known_level) {
                    return Err("Retail variant metadata does not match its key".into());
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{write::GzEncoder, Compression};
    use serde_json::json;
    use sha2::{Digest, Sha256};
    use std::io::Write;

    fn package() -> (Value, DatasetDescriptor) {
        let stamp = chrono::Utc::now().timestamp() - 1;
        let key = "r1:258929:c134:b6652.13578.13730:m9=88.28=6009:l0";
        let value = json!({
            "schema": 2, "product": "retail", "environment": "live", "region": "eu", "market": "eu:cr:3686",
            "meta": {"sourceUpdatedAt": stamp, "generatedAt": stamp, "complete": true},
            "items": {"258929":{"fungible":false}},
            "variants": {(key):{"itemID":258929,"itemLevel":null}},
            "current": {(key):[69990000,69990000,1,1,null,{"cheapestQuantity":1}]},
            "history": {(key):[null,null,null]},
        });
        let descriptor = DatasetDescriptor {
            id: "eu:cr:3686".into(), feature: "market".into(), schema: 2, version: 3,
            generated_at: stamp, source_updated_at: stamp, item_count: 1, size: 1,
            sha256: "a".repeat(64), format: "json".into(), compression: "gzip".into(),
            url: format!("{API_BASE_URL}/marketlens-data/retail/v2/eu/eu-cr-3686-3.json.gz"),
        };
        (value, descriptor)
    }

    #[test]
    fn unchanged_install_skips_work_only_while_active_retail_files_match() {
        let (mut package, descriptor) = package();
        package["meta"]["realmMembers"] = json!([{"id": 564, "name": "Antonidas"}]);
        let dir = std::env::temp_dir().join(format!("marketlens-installed-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let mut download = MarketDownload {
            manifest: Manifest {
                schema: 2, region: "eu".into(), generated_at: descriptor.generated_at,
                signature_algorithm: "Ed25519".into(), public_key: String::new(),
                datasets: vec![descriptor.clone()], signature: String::new(),
            },
            raw_manifest: Value::Null, interface: 120107, packages: vec![(descriptor.id, package)],
            reused: 0, downloaded_bytes: 0, already_installed: false,
            cache: dir.clone(), used: BTreeSet::new(),
        };
        let mut installed = crate::installer::install(dir.clone(), &download, &Default::default()).unwrap();
        installed.finish();
        assert_eq!(installed.installed["eu:cr:3686"].realm_names, Some(vec![String::from("Antonidas")]));
        assert!(crate::installer::is_current(&dir, &download, &installed.installed));

        let mut legacy = installed.installed.clone();
        legacy.get_mut("eu:cr:3686").unwrap().realm_names = None;
        assert!(!crate::installer::is_current(&dir, &download, &legacy));
        let refreshed = crate::installer::install(dir.clone(), &download, &legacy).unwrap();
        assert!(!refreshed.changed);
        assert!(crate::installer::is_current(&dir, &download, &refreshed.installed));

        download.already_installed = true;
        download.packages.clear();
        let unchanged = crate::installer::install(dir.clone(), &download, &installed.installed).unwrap();
        assert!(!unchanged.changed);
        fs::write(dir.join(&installed.installed.values().next().unwrap().local_file), "corrupted").unwrap();
        assert!(!crate::installer::is_current(&dir, &download, &installed.installed));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn product_and_market_contract_are_not_interchangeable() {
        let (mut value, descriptor) = package();
        assert!(validate_package(Product::Retail, "eu", &value, &descriptor).is_ok());
        assert!(package_url(Product::Retail, "eu", &descriptor).is_ok());
        assert!(package_url(Product::Forever, "eu", &descriptor).is_err());
        assert!(!Product::Retail.accepts_market("eu", "eu:cr:03686"));
        assert!(!Product::Retail.accepts_market("eu", "eu:pve:alliance"));
        assert!(Product::Forever.accepts_market("us", "us:pve:alliance"));

        assert!(validate_package(Product::Forever, "eu", &value, &descriptor).is_err());
        value["market"] = json!("eu:cr:3691");
        assert!(validate_package(Product::Retail, "eu", &value, &descriptor).is_err());
        value["market"] = json!("eu:cr:3686");
        value["meta"]["sourceUpdatedAt"] = json!(0);
        assert!(validate_package(Product::Retail, "eu", &value, &descriptor).is_err());
    }

    #[test]
    fn retail_us_packages_use_their_own_region_and_path() {
        let (mut value, mut descriptor) = package();
        descriptor.id = "us:cr:3691".into();
        descriptor.url = format!("{API_BASE_URL}/marketlens-data/retail/v2/us/us-cr-3691-3.json.gz");
        value["region"] = json!("us");
        value["market"] = json!("us:cr:3691");
        value["meta"]["realmMembers"] = json!([{"id": 544, "name": "Fixture"}]);
        assert!(validate_package(Product::Retail, "us", &value, &descriptor).is_ok());
        assert!(package_url(Product::Retail, "us", &descriptor).is_ok());
        assert!(package_url(Product::Retail, "eu", &descriptor).is_err());
        assert!(validate_package(Product::Retail, "eu", &value, &descriptor).is_err());
        let lua = crate::forever_lua::assemble_retail(&[(descriptor.id, value)]).unwrap();
        assert!(lua.contains("realmMembers") && lua.contains("Fixture"));
    }

    #[test]
    fn altered_bytes_and_variant_metadata_are_rejected() {
        let (mut value, mut descriptor) = package();
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(value.to_string().as_bytes()).unwrap();
        let mut compressed = encoder.finish().unwrap();
        descriptor.size = compressed.len() as u64;
        descriptor.sha256 = format!("{:x}", Sha256::digest(&compressed));
        assert!(decode(Product::Retail, "eu", &descriptor, &compressed).is_ok());
        compressed[0] ^= 1;
        assert!(decode(Product::Retail, "eu", &descriptor, &compressed).unwrap_err().contains("SHA-256"));

        let variant = value["variants"].as_object_mut().unwrap().values_mut().next().unwrap();
        variant["itemLevel"] = json!(171);
        assert!(validate_package(Product::Retail, "eu", &value, &descriptor).is_err());
    }
}
