use serde_json::{Map, Value};
use std::{collections::BTreeMap, fmt::Write};

const ROWS_PER_FUNCTION: usize = 128;
const INLINE_METADATA_NODES: usize = 64;

pub(crate) fn object(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or("Expected JSON object".into())
}

fn lua_string(value: &str) -> String {
    let mut out = String::from("\"");
    for byte in value.bytes() {
        match byte {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            32..=126 => out.push(byte as char),
            _ => write!(out, "\\{byte:03}").unwrap(),
        }
    }
    out.push('"');
    out
}

fn lua(value: &Value, out: &mut String) -> Result<(), String> {
    match value {
        Value::Null => out.push_str("nil"),
        Value::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
        Value::Number(value) => {
            if value.as_i64().is_none() && value.as_u64().is_none() {
                return Err("Non-integer Lua value".into());
            }
            write!(out, "{value}").unwrap();
        }
        Value::String(value) => out.push_str(&lua_string(value)),
        Value::Array(values) => {
            out.push('{');
            for (index, value) in values.iter().enumerate() {
                if !value.is_null() {
                    write!(out, "[{}]=", index + 1).unwrap();
                    lua(value, out)?;
                    out.push(',');
                }
            }
            out.push('}');
        }
        Value::Object(values) => {
            out.push('{');
            for (key, value) in values {
                write!(out, "[{}]=", lua_string(key)).unwrap();
                lua(value, out)?;
                out.push(',');
            }
            out.push('}');
        }
    }
    Ok(())
}

// Each function gets a separate Lua constant table. Keep the payload in one
// file and publish the global only after all literal rows have been assigned.
fn append_chunks<T>(
    out: &mut String,
    target: &str,
    rows: impl ExactSizeIterator<Item = T>,
    mut write_row: impl FnMut(&mut String, T) -> Result<(), String>,
) -> Result<(), String> {
    let len = rows.len();
    for (index, row) in rows.enumerate() {
        if index % ROWS_PER_FUNCTION == 0 {
            out.push_str("do\nlocal function fill(rows)\n");
        }
        write_row(out, row)?;
        if (index + 1) % ROWS_PER_FUNCTION == 0 || index + 1 == len {
            writeln!(out, "end\nfill({target})\nend").unwrap();
        }
    }
    Ok(())
}

fn append_rows<'a>(
    out: &mut String,
    target: &str,
    rows: impl ExactSizeIterator<Item = (&'a String, &'a Value)>,
) -> Result<(), String> {
    append_chunks(out, target, rows, |out, (key, value)| {
        let key = if key.parse::<u32>().is_ok_and(|id| id > 0) {
            key.clone()
        } else {
            lua_string(key)
        };
        write!(out, "rows[{key}]=").unwrap();
        lua(value, out)?;
        out.push('\n');
        Ok(())
    })
}

fn fits_literal(value: &Value, remaining: &mut usize) -> bool {
    if *remaining == 0 {
        return false;
    }
    *remaining -= 1;
    match value {
        Value::Array(values) => values.iter().all(|value| fits_literal(value, remaining)),
        Value::Object(values) => values.values().all(|value| fits_literal(value, remaining)),
        _ => true,
    }
}

fn append_metadata_rows<'a>(
    out: &mut String,
    target: &str,
    rows: impl ExactSizeIterator<Item = (String, &'a Value)>,
) -> Result<(), String> {
    let mut nested = Vec::new();
    append_chunks(out, target, rows, |out, (key, value)| {
        let mut remaining = INLINE_METADATA_NODES;
        if fits_literal(value, &mut remaining) {
            write!(out, "rows[{key}]=").unwrap();
            lua(value, out)?;
            out.push('\n');
        } else {
            nested.push((key, value));
        }
        Ok(())
    })?;
    for (key, value) in nested {
        append_metadata(out, &format!("{target}[{key}]"), value)?;
    }
    Ok(())
}

fn append_metadata(out: &mut String, target: &str, value: &Value) -> Result<(), String> {
    let mut remaining = INLINE_METADATA_NODES;
    if fits_literal(value, &mut remaining) {
        write!(out, "{target}=").unwrap();
        lua(value, out)?;
        out.push('\n');
        return Ok(());
    }

    writeln!(out, "{target}={{}}").unwrap();
    match value {
        Value::Object(values) => append_metadata_rows(
            out,
            target,
            values.iter().map(|(key, value)| (lua_string(key), value)),
        ),
        Value::Array(values) => append_metadata_rows(
            out,
            target,
            values
                .iter()
                .enumerate()
                .map(|(index, value)| ((index + 1).to_string(), value)),
        ),
        _ => unreachable!("a scalar fits the literal budget"),
    }
}

fn mode_map(modes: &Value) -> Result<Map<String, Value>, String> {
    let mut map = Map::new();
    for mode in modes.as_array().ok_or("Missing gameModes")? {
        let id = mode["id"].as_str().ok_or("Invalid mode ID")?;
        let rule = mode["ruleset"].as_str().ok_or("Invalid ruleset")?;
        if !id.parse::<u64>().is_ok_and(|id| id > 0)
            || !matches!(rule, "pve" | "pvp" | "rp" | "rppvp")
            || map.insert(id.into(), Value::String(rule.into())).is_some()
        {
            return Err("Invalid or ambiguous GameModeRecordID".into());
        }
    }
    Ok(map)
}

fn merge_items(
    items: &mut BTreeMap<String, Value>,
    source: &Map<String, Value>,
) -> Result<(), String> {
    for (id, item) in source {
        if let Some(previous) = items.get_mut(id) {
            let previous = previous.as_object_mut().ok_or("Invalid item metadata")?;
            for (field, value) in object(item)? {
                if field == "fungible" {
                    let shared = previous.get(field).and_then(Value::as_bool) == Some(true)
                        && value.as_bool() == Some(true);
                    previous.insert(field.clone(), Value::Bool(shared));
                } else if let Some(old) = previous.get(field) {
                    if old != value {
                        return Err("Conflicting item metadata".into());
                    }
                } else {
                    previous.insert(field.clone(), value.clone());
                }
            }
        } else {
            items.insert(id.clone(), item.clone());
        }
    }
    Ok(())
}

fn append_market(out: &mut String, market: &str, package: &Value, fields: &[(&str, &str)]) -> Result<(), String> {
    let key = lua_string(market);
    append_metadata(out, &format!("payload.Meta[{key}]"), &package["meta"])?;
    for (field, source) in fields {
        let target = format!("payload.{field}[{key}]");
        writeln!(out, "{target}={{}}").unwrap();
        append_rows(out, &target, object(&package[*source])?.iter())?;
    }
    Ok(())
}

pub(crate) fn assemble_retail(packages: &[(String, Value)]) -> Result<String, String> {
    let mut items = BTreeMap::new();
    let mut out = String::from(
        "local payload = {Schema=2, Product=\"retail\", Environment=\"live\", Meta={}, Items={}, Current={}, History={}, Variants={}}\n",
    );
    for (market, package) in packages {
        merge_items(&mut items, object(&package["items"])?)?;
        append_market(&mut out, market, package, &[("Current", "current"), ("History", "history"), ("Variants", "variants")])?;
    }
    append_rows(&mut out, "payload.Items", items.iter())?;
    out.push_str("MarketLensRetailData = payload\n");
    Ok(out)
}

pub(crate) fn assemble(
    region: &str,
    modes: &Value,
    packages: &[(String, Value)],
) -> Result<String, String> {
    let modes = mode_map(modes)?;
    let mut items = BTreeMap::new();
    let mut out = String::from("local payload = {\nSchema=2, Product=\"forever\", Environment=\"live\",\nCompanion={gameModes={[");
    write!(out, "{}]=", lua_string(region)).unwrap();
    lua(&Value::Object(modes.clone()), &mut out)?;
    out.push_str("}},\nMeta={}, Items={}, Current={}, History={},\n}\n");

    for (market, package) in packages {
        let rule = market.split(':').nth(1).ok_or("Invalid market")?;
        if !modes.values().any(|mode| mode.as_str() == Some(rule)) {
            return Err("Missing verified GameModeRecordID".into());
        }
        merge_items(&mut items, object(&package["items"])?)?;
        append_market(&mut out, market, package, &[("Current", "current"), ("History", "history")])?;
    }
    append_rows(&mut out, "payload.Items", items.iter())?;
    out.push_str("MarketLensForeverData = payload\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn retail_preserves_modifier_keys_and_sparse_rolling_history() {
        let key = "r1:258929:c134:b6652.13578.13730:m9=88.28=6009:l0";
        let market = "eu:cr:3686";
        let value = json!({
            "items":{"258929":{"fungible":false}},
            "variants":{(key):{"itemID":258929,"itemLevel":null}},
            "current":{(key):[69990000,69990000,1,1,null,{"cheapestQuantity":1}]},
            "history":{(key):[100,null,90]},
            "meta":{"sourceUpdatedAt":100},
        });
        let lua = assemble_retail(&[(market.into(), value)]).unwrap();
        assert!(lua.contains("Product=\"retail\""));
        assert!(lua.contains(&format!("payload.Variants[\"{market}\"]")));
        assert!(lua.contains(&format!("rows[\"{key}\"]={{[1]=100,[3]=90,}}")));
        assert!(lua.ends_with("MarketLensRetailData = payload\n"));
    }

    #[test]
    fn sparse_history_and_numeric_keys() {
        let value = json!({"10940":[100,null,90],"ah:100:20:-4":[1,null,3]});
        let mut source = String::new();
        append_rows(&mut source, "target", value.as_object().unwrap().iter()).unwrap();
        assert!(source.contains("rows[10940]={[1]=100,[3]=90,}"));
        assert!(source.contains("rows[\"ah:100:20:-4\"]={[1]=1,[3]=3,}"));
        assert_eq!(lua_string("\"\n"), "\"\\\"\\010\"");
    }

    #[test]
    fn large_market_has_bounded_functions_and_assigns_global_at_the_end() {
        let current: Map<String, Value> = (1..=300)
            .map(|id| (id.to_string(), json!([id, id * 2])))
            .collect();
        let package = json!({"items":{},"meta":{"complete":true}, "current":current,"history":{}});
        let modes = json!([{"id":"15","ruleset":"pve"}]);
        let source = assemble("eu", &modes, &[("eu:pve:alliance".into(), package)]).unwrap();
        let counts: Vec<_> = source
            .split("local function fill(rows)\n")
            .skip(1)
            .map(|chunk| {
                chunk
                    .lines()
                    .take_while(|line| line.starts_with("rows["))
                    .count()
            })
            .collect();
        assert_eq!(counts, [128, 128, 44]);
        assert_eq!(source.matches("MarketLensForeverData =").count(), 1);
        assert!(source.ends_with("MarketLensForeverData = payload\n"));
    }

    #[test]
    fn large_nested_metadata_keeps_market_keys_and_sparse_values() {
        let equipment: Map<String, Value> = (1..=300)
            .map(|id| (format!("eq1:{id}:l10:c0:b0"), json!([id, null, id * 2])))
            .collect();
        let package = json!({
            "items": {}, "current": {}, "history": {},
            "meta": {"hybridReference": {"equipment": equipment, "modeIDs": {"15": "pve"}}}
        });
        let modes = json!([{"id":"15","ruleset":"pve"}]);
        let source = assemble("eu", &modes, &[("eu:pve:alliance".into(), package)]).unwrap();
        let equipment_target =
            "payload.Meta[\"eu:pve:alliance\"][\"hybridReference\"][\"equipment\"]";
        assert_eq!(
            source.matches(&format!("fill({equipment_target})")).count(),
            3
        );
        assert!(source.contains("rows[\"eq1:300:l10:c0:b0\"]={[1]=300,[3]=600,}"));
        assert!(source.contains("rows[\"modeIDs\"]={[\"15\"]=\"pve\",}"));
        assert!(source.ends_with("MarketLensForeverData = payload\n"));
    }

    #[test]
    fn market_merge_keeps_distinct_books_and_checks_item_metadata() {
        let modes = json!([{"id":"15","ruleset":"pve"}]);
        let left = json!({"items":{"1":{"fungible":true,"quality":1}},"meta":{},"current":{"1":[70]},"history":{}});
        let mut right = json!({"items":{"1":{"fungible":false,"quality":1}},"meta":{},"current":{"1":[80]},"history":{}});
        let books = |right: &Value| {
            [
                ("eu:pve:alliance".into(), left.clone()),
                ("eu:pve:horde".into(), right.clone()),
            ]
        };
        let source = assemble("eu", &modes, &books(&right)).unwrap();
        assert!(source.contains("fill(payload.Current[\"eu:pve:alliance\"])"));
        assert!(source.contains("fill(payload.Current[\"eu:pve:horde\"])"));
        assert!(source.contains("rows[1]={[\"fungible\"]=false,[\"quality\"]=1,}"));
        right["items"]["1"]["quality"] = json!(2);
        assert_eq!(
            assemble("eu", &modes, &books(&right)).unwrap_err(),
            "Conflicting item metadata"
        );
    }
}
