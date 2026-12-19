//! Phase 2 Task 1 bootstrap and architecture guards.

use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("read {rel}: {e}"))
}

#[test]
fn workspace_dependencies_are_exact_pinned() {
    let ws = read("Cargo.toml");
    for needle in [
        r#"png = "=0.18.1""#,
        r#"turbojpeg = { version = "=1.6.0", default-features = false, features = ["cmake", "require-simd"] }"#,
        r#"turbojpeg-sys = "=1.2.0""#,
        r#"thiserror = "=2.0.21""#,
        r#"criterion = "=0.5.1""#,
        r#"image = { version = "=0.25.10""#,
    ] {
        assert!(ws.contains(needle), "root Cargo.toml missing: {needle}");
    }
}

#[test]
fn product_crates_licence_and_forbidden_dependencies() {
    let product = [
        "magick-canonical",
        "magick-core",
        "magick-coders",
        "magick-ops",
        "magick-cli",
        "magick-abi",
    ];
    for name in product {
        let manifest = read(&format!("crates/{name}/Cargo.toml"));
        assert!(
            manifest.contains("license.workspace = true"),
            "{name} must inherit workspace licence"
        );
        for forbidden in ["image", "zune-jpeg", "zune-image", "zune-png", "harness"] {
            assert!(
                !manifest.contains(forbidden),
                "{name} must not depend on forbidden `{forbidden}`"
            );
        }
    }

    let core = read("crates/magick-core/Cargo.toml");
    for forbidden in ["png", "turbojpeg", "serde", "anyhow"] {
        assert!(
            !core.contains(forbidden),
            "magick-core must not depend on `{forbidden}`"
        );
    }
    assert!(core.contains("magick-canonical"));
    assert!(core.contains("thiserror.workspace = true"));

    let ops = read("crates/magick-ops/Cargo.toml");
    // Task 9 parity vectors decode recorded PNG/JPEG through
    // `magick_coders::decode`; `magick-coders` is allowed as a
    // dev-dependency only, never as a product dependency.
    let (ops_deps, ops_dev_deps) = ops
        .split_once("[dev-dependencies]")
        .expect("magick-ops must declare [dev-dependencies]");
    assert!(!ops_deps.contains("magick-coders"));
    assert!(ops_dev_deps.contains("magick-coders"));
    assert!(ops.contains("magick-core"));

    let coders = read("crates/magick-coders/Cargo.toml");
    assert!(!coders.contains("magick-ops"));
    assert!(coders.contains("magick-core"));
    assert!(coders.contains("png.workspace = true"));
    assert!(coders.contains("turbojpeg.workspace = true"));
    assert!(coders.contains("turbojpeg-sys.workspace = true"));

    let canonical = read("crates/magick-canonical/Cargo.toml");
    assert!(canonical.contains("serde.workspace = true"));
    assert!(!canonical.contains("turbojpeg"));
}

#[test]
fn dependency_direction() {
    let cli = read("crates/magick-cli/Cargo.toml");
    for dep in ["magick-core", "magick-coders", "magick-ops"] {
        assert!(cli.contains(dep), "magick-cli must depend on {dep}");
    }
    let abi = read("crates/magick-abi/Cargo.toml");
    assert!(!abi.contains("[dependencies]"));

    let harness = read("harness/Cargo.toml");
    assert!(harness.contains(r#"magick-canonical = { path = "../crates/magick-canonical" }"#));
    for forbidden in ["magick-core", "magick-coders", "magick-ops", "magick-cli"] {
        assert!(
            !harness.contains(forbidden),
            "harness must not depend on product crate `{forbidden}`"
        );
    }
}

#[test]
fn cli_declares_both_binaries() {
    let cli = read("crates/magick-cli/Cargo.toml");
    assert!(cli.contains(r#"name = "magick""#));
    assert!(cli.contains(r#"name = "magick-rs""#));
    assert!(root()
        .join("crates/magick-cli/src/bin/magick-rs.rs")
        .exists());
}

#[test]
fn lockfile_pins_turbojpeg() {
    let lock = read("Cargo.lock");
    assert!(lock.contains("name = \"turbojpeg\"\nversion = \"1.6.0\""));
    assert!(lock.contains("name = \"turbojpeg-sys\"\nversion = \"1.2.0\""));
}

#[test]
fn toolchain_is_pinned() {
    let toolchain = read("rust-toolchain.toml");
    assert!(toolchain.contains(r#"channel = "1.100.1""#));
}

#[test]
fn licence_exception_and_attribution() {
    let deny = read("deny.toml");
    assert!(deny.contains(r#"{ name = "turbojpeg", allow = ["Unlicense"] }"#));
    assert!(deny.contains(r#"{ name = "turbojpeg-sys", allow = ["Unlicense"] }"#));
    for needle in [
        "IJG",
        "Modified BSD-3-Clause",
        "Zlib",
        "docs/license-policy.md",
    ] {
        assert!(
            deny.contains(needle),
            "deny.toml missing comment mention: {needle}"
        );
    }

    let notice = read("NOTICE");
    let normalized: String = notice.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(notice
        .contains("This software is based in part on the work of the Independent JPEG Group."));
    assert!(notice.contains("3.1.0"));
    for needle in [
        "Copyright (C) 2009-2024 D. R. Commander",
        "Copyright (C) 2015 Viktor Szathmáry",
        "Redistribution and use in source and binary forms, with or without modification",
        "Redistributions of source code must retain the above copyright notice",
        "Redistributions in binary form must reproduce the above copyright notice",
        "Neither the name of the libjpeg-turbo Project",
        "THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS \"AS IS\"",
        "POSSIBILITY OF SUCH DAMAGE.",
    ] {
        let needle: String = needle.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            normalized.contains(&needle),
            "NOTICE missing BSD-3 clause text: {needle}"
        );
    }
    assert!(notice.contains("IJG"));
    assert!(notice.contains("Thomas G. Lane"));
    assert!(notice.contains("Unlicense OR MIT"));
    assert!(notice.contains("docs/licenses/libjpeg-turbo/LICENSE.md"));
    assert!(notice.contains("docs/licenses/libjpeg-turbo/README.ijg"));

    let license = read("docs/licenses/libjpeg-turbo/LICENSE.md");
    assert!(license.contains("Independent JPEG Group"));
    assert!(license.contains("Redistributions of source code"));
    let ijg = read("docs/licenses/libjpeg-turbo/README.ijg");
    assert!(ijg.contains("Thomas G. Lane"));
}
