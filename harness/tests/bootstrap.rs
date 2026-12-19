#[test]
fn workspace_licence_and_crate_names() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for name in [
        "magick-core",
        "magick-coders",
        "magick-ops",
        "magick-cli",
        "magick-abi",
    ] {
        assert!(
            root.join("crates").join(name).join("Cargo.toml").exists(),
            "missing crate {name}"
        );
    }
    let ws = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
    assert!(ws.contains(r#"license = "MIT OR Apache-2.0""#));
    assert!(root.join("Cargo.lock").exists());
}

#[test]
fn verdict_serialises_all_four_variants() {
    use magick_harness::compare::Verdict;
    assert_eq!(
        serde_json::to_string(&Verdict::Pass).unwrap(),
        r#"{"type":"pass"}"#
    );
    assert_eq!(
        serde_json::to_string(&Verdict::Divergence("x".into())).unwrap(),
        r#"{"type":"divergence","detail":"x"}"#
    );
    assert_eq!(
        serde_json::to_string(&Verdict::Unsupported("y".into())).unwrap(),
        r#"{"type":"unsupported","detail":"y"}"#
    );
    assert_eq!(
        serde_json::to_string(&Verdict::ErrorHarness("z".into())).unwrap(),
        r#"{"type":"error-harness","detail":"z"}"#
    );
}
