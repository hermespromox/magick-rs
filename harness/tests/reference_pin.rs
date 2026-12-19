use std::fs;
use std::path::{Path, PathBuf};

const VERSION: &str = "7.1.2-38";
const COMMIT_SHA: &str = "66f4398441a0cdc08324962a98b0c472f7df0cee";
const BASE_IMAGE: &str =
    "ubuntu:24.04@sha256:b70dd3c4c01054b2d52f59986b17a9b070612a0a8eee1bc8a8dde885bd120e18";
const CONFIGS: [&str; 3] = ["q8", "q16", "q16-hdri"];
const DIGEST_PREFIX: &str = "ghcr.io/hermespromox/magick-rs-ref@sha256:";

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("harness crate lives directly under the workspace root")
        .to_path_buf()
}

fn read(rel: &str) -> String {
    let path = repo_root().join(rel);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

fn is_digest_reference(reference: &str) -> bool {
    let Some(digest) = reference.strip_prefix(DIGEST_PREFIX) else {
        return false;
    };
    digest.len() == 64
        && digest
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

#[test]
fn pin_toml_matches_reference_spec() {
    let pin = read("reference/pin.toml");
    assert!(
        pin.contains(&format!("version = \"{VERSION}\"")),
        "reference/pin.toml must pin version {VERSION}"
    );
    assert!(
        pin.contains(&format!("commit_sha = \"{COMMIT_SHA}\"")),
        "reference/pin.toml must pin commit {COMMIT_SHA}"
    );
    assert!(
        pin.contains("default = \"q16\""),
        "reference/pin.toml must declare default = \"q16\""
    );
    for config in CONFIGS {
        assert!(
            pin.contains(&format!("[configurations.{config}]")),
            "reference/pin.toml must declare configuration {config}"
        );
    }
}

fn digests_entries() -> Vec<(String, String)> {
    let raw = read("docker/pin/digests.txt");
    assert!(
        !raw.contains("BUILD-PENDING"),
        "docker/pin/digests.txt still contains BUILD-PENDING"
    );

    raw.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            let mut fields = line.split_whitespace();
            let label = fields.next().expect("label").to_string();
            let reference = fields
                .next()
                .unwrap_or_else(|| panic!("missing reference on digests.txt line: {line}"))
                .to_string();
            assert!(
                fields.next().is_none(),
                "unexpected extra field on digests.txt line: {line}"
            );
            (label, reference)
        })
        .collect()
}

fn pinned_reference_for(config: &str) -> String {
    let label = format!("{VERSION}-{config}");
    let entries = digests_entries();
    let matches: Vec<&(String, String)> = entries.iter().filter(|(l, _)| l == &label).collect();
    assert_eq!(
        matches.len(),
        1,
        "docker/pin/digests.txt must contain exactly one `{label}` line"
    );
    let reference = matches[0].1.clone();
    assert!(
        is_digest_reference(&reference),
        "invalid digest reference for {label}: {reference}"
    );
    reference
}

fn pin_oci_images(pin: &str) -> Vec<(String, String)> {
    let mut images = Vec::new();
    let mut current_config: Option<String> = None;
    for raw in pin.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            current_config = line[1..line.len() - 1]
                .strip_prefix("configurations.")
                .map(str::to_string);
        } else if let Some(config) = &current_config {
            if let Some(rest) = line.strip_prefix("oci_image") {
                let rest = rest
                    .trim_start()
                    .strip_prefix('=')
                    .unwrap_or_else(|| panic!("malformed oci_image line: {line}"))
                    .trim();
                let value = rest
                    .strip_prefix('"')
                    .and_then(|inner| inner.strip_suffix('"'))
                    .unwrap_or_else(|| panic!("unquoted oci_image value: {line}"));
                images.push((config.clone(), value.to_string()));
            }
        }
    }
    images
}

#[test]
fn digests_txt_pins_one_digest_per_config() {
    let entries = digests_entries();

    assert_eq!(
        entries.len(),
        CONFIGS.len(),
        "docker/pin/digests.txt must contain exactly one line per config, got {entries:?}"
    );

    for config in CONFIGS {
        let label = format!("{VERSION}-{config}");
        let matches: Vec<&(String, String)> = entries.iter().filter(|(l, _)| l == &label).collect();
        assert_eq!(
            matches.len(),
            1,
            "docker/pin/digests.txt must contain exactly one `{label}` line"
        );
        let reference = &matches[0].1;
        assert!(
            is_digest_reference(reference),
            "invalid digest reference for {label}: {reference}"
        );
    }

    for (label, _) in &entries {
        assert!(
            CONFIGS
                .iter()
                .any(|config| label == &format!("{VERSION}-{config}")),
            "unexpected digests.txt label: {label}"
        );
    }
}

#[test]
fn pin_toml_oci_images_match_pinned_digests_and_provenance() {
    let pin = read("reference/pin.toml");
    let images = pin_oci_images(&pin);
    assert_eq!(
        images.len(),
        CONFIGS.len(),
        "reference/pin.toml must declare exactly one oci_image per config, got {images:?}"
    );

    for config in CONFIGS {
        let matches: Vec<&(String, String)> = images.iter().filter(|(c, _)| c == config).collect();
        assert_eq!(
            matches.len(),
            1,
            "reference/pin.toml must contain exactly one oci_image for {config}"
        );
        let image = &matches[0].1;
        assert!(
            is_digest_reference(image),
            "oci_image for {config} must be an @sha256 digest reference, got: {image}"
        );
        let pinned = pinned_reference_for(config);
        assert_eq!(
            image, &pinned,
            "oci_image for {config} must match docker/pin/digests.txt"
        );

        let provenance = read(&format!("reference/version-{config}.provenance"));
        let fields: Vec<(&str, &str)> = provenance
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(|line| {
                line.split_once('=')
                    .unwrap_or_else(|| panic!("malformed provenance line: {line}"))
            })
            .collect();
        let field = |key: &str| -> &str {
            fields
                .iter()
                .find(|(k, _)| *k == key)
                .unwrap_or_else(|| {
                    panic!("missing `{key}` in reference/version-{config}.provenance")
                })
                .1
        };
        assert_eq!(field("version"), VERSION);
        assert_eq!(field("commit"), COMMIT_SHA);
        assert_eq!(field("config"), config);
        assert_eq!(field("image"), image.as_str());
        assert_eq!(
            field("command"),
            format!("docker run --rm {image} -version").as_str()
        );

        let version_output = read(&format!("reference/version-{config}.txt"));
        assert!(
            version_output.contains(&format!("Version: ImageMagick {VERSION} ")),
            "reference/version-{config}.txt must record the pinned ImageMagick version"
        );
    }
}

#[test]
fn dockerfile_from_uses_pinned_base_digest() {
    let dockerfile = read("docker/ref/Dockerfile");
    let from_line = dockerfile
        .lines()
        .map(str::trim)
        .find(|line| line.to_ascii_uppercase().starts_with("FROM "))
        .expect("docker/ref/Dockerfile must have a FROM line");
    assert!(
        from_line.contains(BASE_IMAGE),
        "first FROM line must pin the base image digest {BASE_IMAGE}, got: {from_line}"
    );
}
