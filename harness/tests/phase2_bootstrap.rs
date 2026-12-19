//! Phase 2 Task 1 bootstrap and architecture guards.

use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("read {rel}: {e}"))
}

/// Collects every TOML section name under which `needle` is declared as a
/// dependency key (or as a `[*.needle]` sub-table), scanning the manifest
/// line by line with an explicit `[header]` state machine.
///
/// Sections are tracked verbatim (`dependencies`, `dev-dependencies`,
/// `build-dependencies`, `target.'cfg(unix)'.dependencies`, ...), so callers
/// can require that `needle` only ever appears under exactly
/// `dev-dependencies`.
fn dependency_sections(manifest: &str, needle: &str) -> Vec<String> {
    let mut section = String::new();
    let mut found = Vec::new();
    for raw in manifest.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(inner) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = inner.trim().to_string();
            // A dependency declared as its own table, e.g.
            // `[dependencies.magick-coders]` or `[dev-dependencies.magick-coders]`.
            if section
                .split('.')
                .any(|segment| segment.trim_matches(|c| c == '"' || c == '\'') == needle)
            {
                found.push(section.clone());
            }
            continue;
        }
        let is_key = line.strip_prefix(needle).is_some_and(|rest| {
            rest.starts_with(|c: char| c.is_whitespace() || c == '=' || c == '.')
        });
        if is_key {
            found.push(section.clone());
        }
    }
    found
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
    let ops_coder_sections = dependency_sections(&ops, "magick-coders");
    assert!(
        !ops_coder_sections.is_empty(),
        "magick-ops must declare magick-coders as a dev-dependency"
    );
    assert!(
        ops_coder_sections.iter().all(|s| s == "dev-dependencies"),
        "magick-coders is only allowed under [dev-dependencies], found in: {ops_coder_sections:?}"
    );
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
fn dependency_section_scanner_rejects_non_dev_sections() {
    let ok = "[dependencies]\nmagick-core = { path = \"../magick-core\" }\n\n\
              [dev-dependencies]\nmagick-coders = { path = \"../magick-coders\" }\n";
    assert_eq!(
        dependency_sections(ok, "magick-coders"),
        vec!["dev-dependencies".to_string()]
    );

    for (bad, expected_section) in [
        (
            "[dependencies]\nmagick-coders = { path = \"../magick-coders\" }\n",
            "dependencies",
        ),
        (
            "[build-dependencies]\nmagick-coders = { path = \"../magick-coders\" }\n",
            "build-dependencies",
        ),
        (
            "[target.'cfg(unix)'.dependencies]\nmagick-coders = { path = \"../magick-coders\" }\n",
            "target.'cfg(unix)'.dependencies",
        ),
        (
            "[dependencies.magick-coders]\npath = \"../magick-coders\"\n",
            "dependencies.magick-coders",
        ),
    ] {
        let sections = dependency_sections(bad, "magick-coders");
        assert_eq!(sections, vec![expected_section.to_string()], "{bad}");
        assert!(
            sections.iter().any(|s| s != "dev-dependencies"),
            "non-dev section must be rejected: {sections:?}"
        );
    }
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
