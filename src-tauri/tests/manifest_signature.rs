#[test]
fn backend_signature_fixture_verifies() {
    let fixture = include_bytes!("manifest_signature.json");
    let manifest = marketlens_companion_lib::security::verify_manifest_bytes(fixture, 1)
        .expect("backend signing fixture must verify");
    assert_eq!(manifest.region, "eu");
    assert_eq!(manifest.datasets.len(), 4);
}
