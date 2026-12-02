use crate::{constants::{schema_supported, EMBEDDED_PUBLIC_KEY_B64}, model::Manifest};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde_json::Value;
use sha2::{Digest, Sha256};

pub fn verify_manifest_bytes(bytes: &[u8], expected_schema: u32) -> Result<Manifest, String> {
    let mut value: Value = serde_json::from_slice(bytes)
        .map_err(|error| format!("Manifest ist kein gültiges JSON: {error}"))?;

    let signature_b64 = {
        let object = value
            .as_object_mut()
            .ok_or_else(|| "Manifest muss ein JSON-Objekt sein.".to_string())?;

        let signature_b64 = object
            .remove("signature")
            .and_then(|value| value.as_str().map(str::to_owned))
            .ok_or_else(|| "Manifest enthält keine Signatur.".to_string())?;

        let schema = object
            .get("schema")
            .and_then(Value::as_u64)
            .ok_or_else(|| "Manifest enthält keine gültige Schema-Version.".to_string())?;
        let schema = u32::try_from(schema)
            .map_err(|_| "Manifest enthält eine ungültige Schema-Version.".to_string())?;
        if !schema_supported(schema) {
            return Err(format!("Nicht unterstütztes Dataset-Schema {schema}."));
        }
        if schema != expected_schema {
            return Err(format!("Manifest-Schema {schema} stimmt nicht mit dem angeforderten Schema {expected_schema} überein."));
        }

        let algorithm = object
            .get("signatureAlgorithm")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if algorithm != "Ed25519" {
            return Err(format!("Nicht unterstützter Signaturalgorithmus: {algorithm}"));
        }

        let manifest_key = object
            .get("publicKey")
            .and_then(Value::as_str)
            .ok_or_else(|| "Manifest enthält keinen Public Key.".to_string())?;
        if manifest_key != EMBEDDED_PUBLIC_KEY_B64 {
            return Err("Der Public Key des Manifests stimmt nicht mit dem fest eingebauten MarketLens-Schlüssel überein.".to_string());
        }

        signature_b64
    };

    let canonical = canonical_json(&value)?;
    verify_ed25519(canonical.as_bytes(), &signature_b64)?;

    value
        .as_object_mut()
        .ok_or_else(|| "Manifest muss ein JSON-Objekt sein.".to_string())?
        .insert("signature".to_string(), Value::String(signature_b64));
    let manifest: Manifest = serde_json::from_value(value)
        .map_err(|error| format!("Manifest-Struktur ist ungültig: {error}"))?;

    Ok(manifest)
}

pub fn verify_sha256(bytes: &[u8], expected_hex: &str) -> Result<(), String> {
    let actual = sha256_hex(bytes);
    if !constant_time_ascii_eq(&actual, &expected_hex.to_ascii_lowercase()) {
        return Err(format!("SHA-256-Prüfung fehlgeschlagen. Erwartet {expected_hex}, erhalten {actual}."));
    }
    Ok(())
}

pub fn public_key_fingerprint() -> String {
    let decoded = STANDARD.decode(EMBEDDED_PUBLIC_KEY_B64).unwrap_or_default();
    let hash = sha256_hex(&decoded);
    format!("SHA256:{}", &hash[..16.min(hash.len())])
}

pub fn canonical_json(value: &Value) -> Result<String, String> {
    let mut output = String::new();
    write_canonical(value, &mut output)?;
    Ok(output)
}

fn verify_ed25519(message: &[u8], signature_b64: &str) -> Result<(), String> {
    let public_key = STANDARD
        .decode(EMBEDDED_PUBLIC_KEY_B64)
        .map_err(|error| format!("Eingebauter Public Key ist ungültig: {error}"))?;
    let public_key: [u8; 32] = public_key
        .try_into()
        .map_err(|_| "Eingebauter Public Key hat eine ungültige Länge.".to_string())?;
    let verifying_key = VerifyingKey::from_bytes(&public_key)
        .map_err(|error| format!("Eingebauter Public Key ist kein gültiger Ed25519-Key: {error}"))?;

    let signature = STANDARD
        .decode(signature_b64)
        .map_err(|error| format!("Manifest-Signatur ist ungültiges Base64: {error}"))?;
    let signature = Signature::from_slice(&signature)
        .map_err(|error| format!("Manifest-Signatur hat eine ungültige Länge: {error}"))?;

    verifying_key
        .verify(message, &signature)
        .map_err(|_| "Ed25519-Signatur des Manifests ist ungültig.".to_string())
}

fn write_canonical(value: &Value, out: &mut String) -> Result<(), String> {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
        Value::Number(number) => out.push_str(&number.to_string()),
        Value::String(value) => {
            out.push_str(&serde_json::to_string(value).map_err(|error| error.to_string())?);
        }
        Value::Array(values) => {
            out.push('[');
            for (index, item) in values.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_canonical(item, out)?;
            }
            out.push(']');
        }
        Value::Object(values) => {
            let mut keys: Vec<&String> = values.keys().collect();
            keys.sort_unstable();
            out.push('{');
            for (index, key) in keys.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(*key).map_err(|error| error.to_string())?);
                out.push(':');
                if let Some(item) = values.get(*key) {
                    write_canonical(item, out)?;
                }
            }
            out.push('}');
        }
    }
    Ok(())
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn constant_time_ascii_eq(left: &str, right: &str) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0u8;
    for (a, b) in left.bytes().zip(right.bytes()) {
        diff |= a ^ b;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn canonical_json_sorts_object_keys_recursively() {
        let value = json!({"z": 1, "a": {"y": 2, "b": 3}, "arr": [{"c": 1, "a": 2}]});
        assert_eq!(canonical_json(&value).unwrap(), r#"{"a":{"b":3,"y":2},"arr":[{"a":2,"c":1}],"z":1}"#);
    }

    #[test]
    fn sha256_verification_rejects_mismatch() {
        assert!(verify_sha256(b"marketlens", "00").is_err());
    }
}
