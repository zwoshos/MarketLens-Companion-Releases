use crate::{
    market_v2::{self, Product},
    model::{Catalog, CatalogCommodity, CatalogConnectedRealm, CatalogRealm, CatalogRegion, DatasetDescriptor},
};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RetailCatalog {
    markets: Vec<RetailMarket>,
    connected_realms: Vec<ConnectedRealm>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RetailMarket {
    key: String,
    available: bool,
    dataset: Option<DatasetDescriptor>,
    connected_realm_id: Option<u64>,
}

#[derive(Deserialize)]
struct ConnectedRealm {
    id: u64,
    name: Option<String>,
    market: Option<String>,
    realms: Vec<CatalogRealm>,
}

pub async fn fetch_catalog(region: &str) -> Result<Catalog, String> {
    catalog_from_value(region, market_v2::catalog(Product::Retail, region).await?)
}

fn catalog_from_value(region: &str, value: serde_json::Value) -> Result<Catalog, String> {
    let catalog: RetailCatalog = serde_json::from_value(value).map_err(|e| format!("Retail-Katalog ist ungültig: {e}"))?;
    let mut markets = BTreeMap::new();
    let mut generated_at = 0;
    for market in catalog.markets {
        let expected = market.connected_realm_id.map_or_else(|| format!("{region}:commodities"), |id| format!("{region}:cr:{id}"));
        if market.key != expected || !Product::Retail.accepts_market(region, &market.key)
            || market.dataset.is_some() != market.available
        {
            return Err("Invalid Retail catalog market".into());
        }
        if let Some(dataset) = &market.dataset {
            if dataset.id != market.key {
                return Err("Retail catalog market does not match its dataset".into());
            }
            market_v2::package_url(Product::Retail, region, dataset)?;
            generated_at = generated_at.max(dataset.generated_at);
        }
        if markets.insert(market.key.clone(), market).is_some() {
            return Err("Duplicate Retail catalog market".into());
        }
    }

    let mut realm_ids = BTreeSet::new();
    let mut member_ids = BTreeSet::new();
    let mut groups = Vec::new();
    for group in catalog.connected_realms {
        if group.id == 0 || !realm_ids.insert(group.id) || group.realms.iter().any(|r| r.id == 0 || !member_ids.insert(r.id)) {
            return Err("Duplicate or invalid Retail realm mapping".into());
        }
        let market = match group.market {
            Some(key) => {
                if key != format!("{region}:cr:{}", group.id) {
                    return Err("Invalid Retail realm market mapping".into());
                }
                Some(markets.remove(&key).ok_or("Unknown Retail realm market")?)
            }
            None => None,
        };
        groups.push(CatalogConnectedRealm {
            id: group.id, name: group.name, realms: group.realms,
            available: market.as_ref().is_some_and(|m| m.available),
            datasets: market.and_then(|m| m.dataset).into_iter().collect(),
        });
    }
    if markets.values().any(|m| m.available && m.connected_realm_id.is_some()) {
        return Err("Retail catalog has an available market without realm mapping".into());
    }
    let commodities = markets.remove(&format!("{region}:commodities")).map(|m| CatalogCommodity {
        available: m.available,
        source_updated_at: m.dataset.as_ref().map_or(0, |d| d.source_updated_at),
        datasets: m.dataset.into_iter().collect(),
    });
    let regions = HashMap::from([(region.to_string(), CatalogRegion { commodities, connected_realms: groups })]);
    Ok(Catalog { schema: 2, generated_at, regions })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn retailer_catalog_preserves_realm_names_and_withholds_unavailable_markets() {
        let raw = json!({
            "markets": [{"key":"eu:cr:3686","available":false,"dataset":null,"connectedRealmId":3686}],
            "connectedRealms":[{"id":3686,"name":"Antonidas","market":"eu:cr:3686",
                "realms":[{"id":369,"name":"Antonidas","slug":"antonidas","locale":"deDE"}]}],
        });
        let data = catalog_from_value("eu", raw.clone()).unwrap();
        let region = &data.regions["eu"];
        assert_eq!(region.connected_realms[0].realms[0].name, "Antonidas");
        assert!(!region.connected_realms[0].available);
        let mut invalid = raw;
        invalid["connectedRealms"][0]["market"] = json!("eu:cr:3691");
        assert!(catalog_from_value("eu", invalid).is_err());
    }
}
