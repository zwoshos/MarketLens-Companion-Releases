use crate::{
    constants::{schema_supported, API_BASE_URL, MAX_API_JSON_BYTES, MAX_COMPRESSED_DATASET_BYTES, USER_AGENT},
    model::{Catalog, DatasetDescriptor, Manifest, Settings},
    security,
};
use reqwest::{header, redirect::Policy, Client, Url};
use std::time::Duration;

#[derive(Clone)]
pub struct MarketLensClient {
    api_client: Client,
    dataset_client: Client,
}

impl MarketLensClient {
    pub fn new() -> Result<Self, String> {
        let api_client = Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(120))
            .redirect(Policy::none())
            .build()
            .map_err(|error| format!("HTTP-Client konnte nicht erstellt werden: {error}"))?;

        // Dataset hashes are calculated over the compressed .lua.gz bytes. Keep the
        // transport client from transparently decoding Content-Encoding so SHA-256,
        // manifest size and the bytes written to the staging pipeline stay identical.
        let dataset_client = Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(120))
            .redirect(Policy::none())
            .no_gzip()
            .no_brotli()
            .no_deflate()
            .no_zstd()
            .build()
            .map_err(|error| format!("Dataset-HTTP-Client konnte nicht erstellt werden: {error}"))?;

        Ok(Self { api_client, dataset_client })
    }

    pub async fn fetch_catalog(&self, region: &str, schema: u32) -> Result<Catalog, String> {
        ensure_supported_schema(schema)?;
        let mut url = Url::parse(&format!("{API_BASE_URL}/api/marketlens/retail/v{schema}/catalog.php"))
            .map_err(|error| format!("Ungültige Catalog-URL: {error}"))?;
        url.query_pairs_mut().append_pair("region", region);

        let mut response = self
            .api_client
            .get(url)
            .header(header::ACCEPT, "application/json")
            .send()
            .await
            .map_err(|error| format!("MarketLens-Katalog konnte nicht geladen werden: {error}"))?;

        let status = response.status();
        if !status.is_success() {
            return Err(format!("MarketLens-Katalog antwortete mit HTTP {status}."));
        }

        if response.content_length().is_some_and(|length| length > MAX_API_JSON_BYTES) {
            return Err("MarketLens-Katalog ist unerwartet groß.".to_string());
        }
        let bytes = read_bounded(&mut response, MAX_API_JSON_BYTES).await?;
        if bytes.len() as u64 > MAX_API_JSON_BYTES {
            return Err("MarketLens-Katalog überschreitet das maximale Größenlimit.".to_string());
        }
        let catalog = serde_json::from_slice::<Catalog>(&bytes)
            .map_err(|error| format!("MarketLens-Katalog ist ungültig: {error}"))?;
        if catalog.schema != schema {
            return Err(format!(
                "Catalog-Schema {} stimmt nicht mit dem angeforderten Schema {schema} überein.",
                catalog.schema
            ));
        }
        Ok(catalog)
    }

    pub async fn fetch_manifest(&self, settings: &Settings, schema: u32) -> Result<Manifest, String> {
        ensure_supported_schema(schema)?;
        if !settings.features.current && !settings.features.history {
            return Err("Mindestens ein Datentyp muss ausgewählt sein.".to_string());
        }

        let mut url = Url::parse(&format!("{API_BASE_URL}/api/marketlens/retail/v{schema}/manifest.php"))
            .map_err(|error| format!("Ungültige Manifest-URL: {error}"))?;
        {
            let mut query = url.query_pairs_mut();
            query.append_pair("region", &settings.region);
            if !settings.selected_realms.is_empty() {
                let realms = settings
                    .selected_realms
                    .iter()
                    .map(u64::to_string)
                    .collect::<Vec<_>>()
                    .join(",");
                query.append_pair("realms", &realms);
            }
            let mut features = Vec::new();
            if settings.features.current {
                features.push("current");
            }
            if settings.features.history {
                features.push("history");
            }
            query.append_pair("features", &features.join(","));
        }

        let mut response = self
            .api_client
            .get(url)
            .header(header::ACCEPT, "application/json")
            .send()
            .await
            .map_err(|error| format!("MarketLens-Manifest konnte nicht geladen werden: {error}"))?;
        let status = response.status();
        if !status.is_success() {
            return Err(format!("MarketLens-Manifest antwortete mit HTTP {status}."));
        }

        if response.content_length().is_some_and(|length| length > MAX_API_JSON_BYTES) {
            return Err("MarketLens-Manifest ist unerwartet groß.".to_string());
        }
        let bytes = read_bounded(&mut response, MAX_API_JSON_BYTES).await?;
        if bytes.len() as u64 > MAX_API_JSON_BYTES {
            return Err("MarketLens-Manifest überschreitet das maximale Größenlimit.".to_string());
        }
        let manifest = security::verify_manifest_bytes(&bytes, schema)?;
        if manifest.region != settings.region { return Err("Manifest region mismatch.".into()); }
        let raw: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e|e.to_string())?;
        if raw.get("product").and_then(serde_json::Value::as_str)!=Some("retail") { return Err("Manifest product mismatch.".into()); }
        Ok(manifest)
    }

    pub async fn download_dataset(&self, descriptor: &DatasetDescriptor) -> Result<Vec<u8>, String> {
        validate_descriptor(descriptor)?;
        let url = Url::parse(&descriptor.url)
            .map_err(|error| format!("Dataset-URL ist ungültig: {error}"))?;
        let allowed_path = format!("/marketlens-data/v{}/", descriptor.schema);
        if url.scheme() != "https"
            || url.host_str() != Some("marketlens.wow-codex.de")
            || url.port_or_known_default() != Some(443)
            || !url.username().is_empty()
            || url.password().is_some()
            || !url.path().starts_with(&allowed_path)
        {
            return Err(format!("Dataset {} verweist nicht auf einen erlaubten MarketLens-Dataset-Pfad.", descriptor.id));
        }

        let mut response = self
            .dataset_client
            .get(url)
            .header(header::ACCEPT, "application/octet-stream")
            .header(header::ACCEPT_ENCODING, "identity")
            .send()
            .await
            .map_err(|error| format!("Dataset {} konnte nicht geladen werden: {error}", descriptor.id))?;
        let status = response.status();
        if !status.is_success() {
            return Err(format!("Dataset {} antwortete mit HTTP {status}.", descriptor.id));
        }

        if let Some(length) = response.content_length() {
            if length > MAX_COMPRESSED_DATASET_BYTES {
                return Err(format!("Dataset {} ist unerwartet groß ({length} Bytes).", descriptor.id));
            }
        }

        let bytes = read_bounded(&mut response, MAX_COMPRESSED_DATASET_BYTES).await?;
        if bytes.len() as u64 > MAX_COMPRESSED_DATASET_BYTES {
            return Err(format!("Dataset {} überschreitet das maximale Download-Limit.", descriptor.id));
        }
        if descriptor.size > 0 && bytes.len() as u64 != descriptor.size {
            return Err(format!(
                "Dataset {} hat eine unerwartete Größe. Manifest: {} Bytes, Download: {} Bytes.",
                descriptor.id,
                descriptor.size,
                bytes.len()
            ));
        }
        security::verify_sha256(&bytes, &descriptor.sha256)?;
        Ok(bytes.to_vec())
    }
}

pub fn validate_descriptor(descriptor: &DatasetDescriptor) -> Result<(), String> {
    ensure_supported_schema(descriptor.schema)?;
    if descriptor.format != "lua" {
        return Err(format!("Dataset {} verwendet das nicht unterstützte Format {}.", descriptor.id, descriptor.format));
    }
    if descriptor.compression != "gzip" {
        return Err(format!("Dataset {} verwendet die nicht unterstützte Kompression {}.", descriptor.id, descriptor.compression));
    }
    if descriptor.size > MAX_COMPRESSED_DATASET_BYTES {
        return Err(format!("Dataset {} ist laut Manifest zu groß.", descriptor.id));
    }
    if descriptor.sha256.len() != 64 || !descriptor.sha256.chars().all(|character| character.is_ascii_hexdigit()) {
        return Err(format!("Dataset {} enthält keinen gültigen SHA-256-Wert.", descriptor.id));
    }
    Ok(())
}

fn ensure_supported_schema(schema: u32) -> Result<(), String> {
    if schema_supported(schema) {
        Ok(())
    } else {
        Err(format!("Nicht unterstütztes MarketLens-Datenschema {schema}."))
    }
}

async fn read_bounded(response: &mut reqwest::Response, limit: u64) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        if data.len() as u64 + chunk.len() as u64 > limit { return Err("Response too large".into()); }
        data.extend_from_slice(&chunk);
    }
    Ok(data)
}
