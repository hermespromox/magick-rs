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
