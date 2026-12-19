use magick_harness::case::Config;
use magick_harness::compare::Verdict;
use magick_harness::coverage::*;
use magick_harness::inventory::{CommandEntry, FormatEntry, Provenance};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn entry() -> CoverageEntry {
    CoverageEntry {
        feature: "PNG".into(),
        kind: FeatureKind::Format,
        variants: vec!["decode".into(), "encode".into()],
        status: Status::Partial,
        configs: BTreeMap::from([
            (
                Config::Q8,
                ConfigCoverage {
                    fixture_ids: vec!["decode@q8".into(), "encode@q8".into()],
                },
            ),
            (
                Config::Q16,
                ConfigCoverage {
                    fixture_ids: vec!["decode@q16".into(), "encode@q16".into()],
                },
            ),
            (
                Config::Q16Hdri,
                ConfigCoverage {
                    fixture_ids: vec!["decode@q16-hdri".into(), "encode@q16-hdri".into()],
                },
            ),
        ]),
    }
}
fn pass(c: Config, v: &str) -> VerifiedResult {
    pass_for("PNG", c, v)
}

fn pass_for(feature: &str, c: Config, v: &str) -> VerifiedResult {
    VerifiedResult {
        feature: feature.to_string(),
        fixture_id: format!("{v}@{}", c.as_str()),
        config: c,
        variant: v.to_string(),
        verdict: Verdict::Pass,
        sha256_checked: true,
    }
}

fn all_passes() -> Vec<VerifiedResult> {
    let mut r = Vec::new();
    for c in [Config::Q8, Config::Q16, Config::Q16Hdri] {
        r.push(pass(c, "decode"));
        r.push(pass(c, "encode"));
    }
    r
}

#[test]
fn one_variant_pass_is_not_validation() {
    let mut e = vec![entry()];
    let r = vec![pass(Config::Q16, "decode")];
    update_from_results(&mut e, &r);
    assert_eq!(e[0].status, Status::Partial);
    assert!(validate_coverage(&e, &r).is_ok());
}

#[test]
fn all_variants_all_configs_pass_promotes() {
    let mut e = vec![entry()];
    let mut r = Vec::new();
    for c in [Config::Q8, Config::Q16, Config::Q16Hdri] {
        r.push(pass(c, "decode"));
        r.push(pass(c, "encode"));
    }
    update_from_results(&mut e, &r);
    assert_eq!(e[0].status, Status::DiffValidated);
    assert!(validate_coverage(&e, &r).is_ok());
}

#[test]
fn validation_rejects_unhashchecked_or_unknown_fixture() {
    let mut e = vec![entry()];
    e[0].status = Status::DiffValidated;
    let r = vec![VerifiedResult {
        sha256_checked: false,
        ..pass(Config::Q16, "decode")
    }];
    assert!(validate_coverage(&e, &r).is_err());
}

#[test]
fn complete_set_with_all_unhashchecked_stays_partial_and_invalid() {
    let mut e = vec![entry()];
    let mut r = all_passes();
    for result in &mut r {
        result.sha256_checked = false;
    }
    update_from_results(&mut e, &r);
    assert_eq!(e[0].status, Status::Partial);
    assert!(validate_coverage(&e, &r).is_err());
}

#[test]
fn complete_set_with_single_unhashchecked_stays_partial_and_is_rejected() {
    let mut e = vec![entry()];
    let mut r = all_passes();
    // all_passes starts with Q8 decode.
    r[0].sha256_checked = false;
    update_from_results(&mut e, &r);
    assert_eq!(e[0].status, Status::Partial);
    // Claiming DiffValidated without that hash-checked pass is rejected.
    e[0].status = Status::DiffValidated;
    let errors = validate_coverage(&e, &r).unwrap_err();
    assert!(errors
        .iter()
        .any(|msg| msg.contains("decode") && msg.contains("q8")));
}

#[test]
fn record_fixture_ids_only_valid_pass_sorted_and_deduplicated() {
    let mut e = build_coverage(&[format("PNG", "rw-")], &[]);
    let r = vec![
        pass(Config::Q8, "encode"),
        pass(Config::Q8, "decode"),
        pass(Config::Q8, "decode"),
        VerifiedResult {
            sha256_checked: false,
            ..pass(Config::Q16, "encode")
        },
        VerifiedResult {
            verdict: Verdict::Divergence("differs".into()),
            ..pass(Config::Q16, "encode")
        },
        VerifiedResult {
            feature: "PNG".into(),
            fixture_id: "foreign@q16".into(),
            config: Config::Q16,
            variant: "unrelated".into(),
            verdict: Verdict::Pass,
            sha256_checked: true,
        },
    ];
    record_fixture_ids(&mut e, &r);
    assert_eq!(
        e[0].configs[&Config::Q8].fixture_ids,
        vec!["decode@q8", "encode@q8"]
    );
    assert!(e[0].configs[&Config::Q16].fixture_ids.is_empty());
    assert!(e[0].configs[&Config::Q16Hdri].fixture_ids.is_empty());
    assert_eq!(e[0].status, Status::NotImplemented);
}

#[test]
fn features_with_same_variants_are_isolated() {
    let mut e = build_coverage(&[format("PNG", "rw-"), format("JPEG", "rw-")], &[]);
    let r = all_passes(); // all carry feature = "PNG"

    record_fixture_ids(&mut e, &r);
    update_from_results(&mut e, &r);

    assert_eq!(e[0].feature, "PNG");
    assert_eq!(e[0].status, Status::DiffValidated);
    for config in [Config::Q8, Config::Q16, Config::Q16Hdri] {
        assert_eq!(
            e[0].configs[&config].fixture_ids,
            vec![
                format!("decode@{}", config.as_str()),
                format!("encode@{}", config.as_str())
            ]
        );
    }

    assert_eq!(e[1].feature, "JPEG");
    assert_eq!(e[1].status, Status::NotImplemented);
    assert!(e[1]
        .configs
        .values()
        .all(|config| config.fixture_ids.is_empty()));
    assert!(validate_coverage(&e, &r).is_ok());

    // A JPEG-feature result only affects JPEG.
    let jpeg_results = all_passes()
        .into_iter()
        .map(|mut result| {
            result.feature = "JPEG".into();
            result
        })
        .collect::<Vec<_>>();
    record_fixture_ids(&mut e, &jpeg_results);
    update_from_results(&mut e, &jpeg_results);
    assert_eq!(e[1].status, Status::DiffValidated);
}

#[test]
fn record_fixture_ids_skips_missing_config_instead_of_creating_it() {
    let mut e = build_coverage(&[format("PNG", "rw-")], &[]);
    e[0].configs.remove(&Config::Q16);
    let r = all_passes();
    record_fixture_ids(&mut e, &r);
    assert!(!e[0].configs.contains_key(&Config::Q16));
    assert!(e[0].configs[&Config::Q8]
        .fixture_ids
        .contains(&"decode@q8".to_string()));
}

#[test]
fn missing_one_config_stays_partial() {
    let mut e = vec![entry()];
    let mut r = Vec::new();
    for c in [Config::Q8, Config::Q16] {
        r.push(pass(c, "decode"));
        r.push(pass(c, "encode"));
    }
    update_from_results(&mut e, &r);
    assert_eq!(e[0].status, Status::Partial);
    assert!(validate_coverage(&e, &r).is_ok());
}

#[test]
fn missing_one_variant_stays_partial() {
    let mut e = vec![entry()];
    let r = vec![
        pass(Config::Q8, "decode"),
        pass(Config::Q16, "decode"),
        pass(Config::Q16Hdri, "decode"),
    ];
    update_from_results(&mut e, &r);
    assert_eq!(e[0].status, Status::Partial);
    assert!(validate_coverage(&e, &r).is_ok());
}

#[test]
fn non_pass_verdicts_do_not_count() {
    let mut e = vec![entry()];
    let mut r = all_passes();
    for result in &mut r {
        result.verdict = Verdict::Divergence("differs".into());
    }
    update_from_results(&mut e, &r);
    assert_eq!(e[0].status, Status::Partial);
    // A Partial entry with zero passing results is rejected.
    assert!(validate_coverage(&e, &r).is_err());
}

#[test]
fn unknown_or_foreign_fixture_id_does_not_count() {
    let mut e = vec![entry()];
    let mut r = all_passes();
    for result in &mut r {
        result.fixture_id = "unknown@q".into();
    }
    update_from_results(&mut e, &r);
    assert_eq!(e[0].status, Status::Partial);
    assert!(validate_coverage(&e, &r).is_err());
}

#[test]
fn validation_rejects_diff_validated_missing_a_config() {
    let mut e = vec![entry()];
    e[0].configs.remove(&Config::Q16Hdri);
    e[0].status = Status::DiffValidated;
    let r = all_passes();
    let errors = validate_coverage(&e, &r).unwrap_err();
    assert!(errors.iter().any(|msg| msg.contains("q16-hdri")));
}

#[test]
fn validation_rejects_diff_validated_losing_a_passing_result() {
    let mut e = vec![entry()];
    let r = all_passes();
    update_from_results(&mut e, &r);
    assert_eq!(e[0].status, Status::DiffValidated);
    // No automatic demotion: dropping a result leaves the status as-is...
    let shorter: Vec<VerifiedResult> = r.iter().skip(1).cloned().collect();
    update_from_results(&mut e, &shorter);
    assert_eq!(e[0].status, Status::DiffValidated);
    // ...and validation catches the missing evidence.
    assert!(validate_coverage(&e, &shorter).is_err());
}

#[test]
fn validation_rejects_partial_with_zero_passing_results() {
    let e = vec![entry()];
    let r = vec![VerifiedResult {
        verdict: Verdict::Unsupported("not recorded".into()),
        ..pass(Config::Q16, "decode")
    }];
    assert!(validate_coverage(&e, &r).is_err());
}

#[test]
fn validation_rejects_duplicate_features() {
    let e = vec![entry(), entry()];
    let r = all_passes();
    let errors = validate_coverage(&e, &r).unwrap_err();
    assert!(errors.iter().any(|msg| msg.contains("duplicate")));
}

#[test]
fn validation_rejects_diff_validated_with_no_variants() {
    let mut e = vec![entry()];
    e[0].variants.clear();
    e[0].status = Status::DiffValidated;
    assert!(validate_coverage(&e, &[]).is_err());
}

#[test]
fn status_and_kind_serialise_as_snake_case_tokens() {
    assert_eq!(
        serde_json::to_string(&Status::NotImplemented).unwrap(),
        "\"not_implemented\""
    );
    assert_eq!(
        serde_json::to_string(&Status::Partial).unwrap(),
        "\"partial\""
    );
    assert_eq!(
        serde_json::to_string(&Status::DiffValidated).unwrap(),
        "\"diff_validated\""
    );
    assert_eq!(
        serde_json::to_string(&FeatureKind::Format).unwrap(),
        "\"format\""
    );
    assert_eq!(
        serde_json::to_string(&FeatureKind::Command).unwrap(),
        "\"command\""
    );
}

fn format(name: &str, mode: &str) -> FormatEntry {
    FormatEntry {
        name: name.into(),
        module: String::new(),
        mode: mode.into(),
        description: format!("{name} format"),
    }
}

fn command(name: &str) -> CommandEntry {
    CommandEntry {
        name: name.into(),
        summary: format!("{name} command"),
    }
}

#[test]
fn build_coverage_seeds_variants_from_format_mode() {
    let formats = vec![
        format("PNG", "rw-"),
        format("JPG", "r--"),
        format("TXT", "-w-"),
        format("TXT2", "rw+"),
        format("FTP", "---"),
    ];
    let commands = vec![command("-resize"), command("-blur")];
    let entries = build_coverage(&formats, &commands);

    assert_eq!(entries.len(), 7);
    let by_name = |name: &str| entries.iter().find(|e| e.feature == name).unwrap();
    assert_eq!(by_name("PNG").variants, vec!["decode", "encode"]);
    assert_eq!(by_name("JPG").variants, vec!["decode"]);
    assert_eq!(by_name("TXT").variants, vec!["encode"]);
    assert_eq!(by_name("TXT2").variants, vec!["decode", "encode"]);
    assert!(by_name("FTP").variants.is_empty());
    assert_eq!(by_name("-resize").kind, FeatureKind::Command);
    assert_eq!(by_name("-resize").variants, vec!["invoke"]);

    for e in &entries {
        assert_eq!(e.status, Status::NotImplemented);
        assert_eq!(e.configs.len(), 3);
        for c in [Config::Q8, Config::Q16, Config::Q16Hdri] {
            assert!(e.configs[&c].fixture_ids.is_empty());
        }
    }
}

#[test]
fn build_coverage_collapses_duplicate_features() {
    let entries = build_coverage(
        &[format("PNG", "rw-"), format("PNG", "rw-")],
        &[command("-alpha"), command("-alpha"), command("-blur")],
    );
    assert_eq!(entries.len(), 3);
    let mut features: Vec<_> = entries.iter().map(|e| e.feature.as_str()).collect();
    features.sort_unstable();
    assert_eq!(features, vec!["-alpha", "-blur", "PNG"]);
}

#[test]
fn build_coverage_with_empty_variants_never_promotes() {
    let mut entries = build_coverage(&[format("FTP", "---")], &[]);
    assert_eq!(entries.len(), 1);
    update_from_results(&mut entries, &[]);
    assert_eq!(entries[0].status, Status::NotImplemented);
    entries[0].status = Status::DiffValidated;
    assert!(validate_coverage(&entries, &[]).is_err());
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("harness lives at workspace root")
        .to_path_buf()
}

fn read_inventory<T: serde::de::DeserializeOwned>(name: &str) -> T {
    let path = repo_root().join("inventory").join(name);
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    serde_json::from_str(&text)
        .unwrap_or_else(|error| panic!("cannot parse {}: {error}", path.display()))
}

#[test]
fn committed_coverage_matches_inventory_and_phase2_ruling() {
    let formats: magick_harness::inventory::FormatsFile = read_inventory("formats.json");
    let commands: magick_harness::inventory::CommandsFile = read_inventory("commands.json");
    let expected = build_coverage(&formats.formats, &commands.commands);
    let file: CoverageFile = read_inventory("coverage.json");

    // Same feature/variant universe and entry count as the inventory; only the
    // statuses and recorded fixture ids reflect the Phase 2 ruling E promotion.
    assert_eq!(file.entries.len(), expected.len());
    assert_eq!(file.entries.len(), 266 + 263);
    assert_eq!(file.entries.len(), 529);
    for (actual, reference) in file.entries.iter().zip(&expected) {
        assert_eq!(actual.feature, reference.feature);
        assert_eq!(actual.kind, reference.kind);
        assert_eq!(actual.variants, reference.variants);
        assert_eq!(actual.configs.len(), 3);
        for config in [Config::Q8, Config::Q16, Config::Q16Hdri] {
            assert!(actual.configs.contains_key(&config));
        }
    }

    let by_feature = |name: &str| {
        file.entries
            .iter()
            .find(|e| e.feature == name)
            .unwrap_or_else(|| panic!("missing coverage entry {name}"))
    };

    let identify = by_feature("-identify");
    assert_eq!(identify.kind, FeatureKind::Command);
    assert_eq!(identify.status, Status::DiffValidated);
    assert_eq!(
        identify.configs[&Config::Q8].fixture_ids,
        vec!["identify-png-rgb@q8"]
    );
    assert_eq!(
        identify.configs[&Config::Q16].fixture_ids,
        vec!["identify-png-rgb@q16"]
    );
    assert_eq!(
        identify.configs[&Config::Q16Hdri].fixture_ids,
        vec!["identify-png-rgb@q16-hdri"]
    );

    let png = by_feature("PNG*");
    assert_eq!(png.kind, FeatureKind::Format);
    assert_eq!(png.status, Status::Partial);
    assert_eq!(
        png.configs[&Config::Q16].fixture_ids,
        vec![
            "png-gray-to-png@q16",
            "png-palette-to-png@q16",
            "png-rgba-resize50@q16",
            "png-rgba-to-png@q16",
            "png-rgba-to-ppm@q16",
        ]
    );
    assert!(png.configs[&Config::Q8].fixture_ids.is_empty());
    assert!(png.configs[&Config::Q16Hdri].fixture_ids.is_empty());

    let jpeg = by_feature("JPEG*");
    assert_eq!(jpeg.kind, FeatureKind::Format);
    assert_eq!(jpeg.status, Status::Partial);
    assert_eq!(
        jpeg.configs[&Config::Q16].fixture_ids,
        vec![
            "jpeg-420-resize64@q16",
            "jpeg-progressive-to-png@q16",
            "jpeg-q95-to-ppm@q16",
        ]
    );
    assert!(jpeg.configs[&Config::Q8].fixture_ids.is_empty());
    assert!(jpeg.configs[&Config::Q16Hdri].fixture_ids.is_empty());

    // Every other entry stays not_implemented with no recorded fixtures.
    for entry in &file.entries {
        if matches!(entry.feature.as_str(), "-identify" | "PNG*" | "JPEG*") {
            continue;
        }
        assert_eq!(
            entry.status,
            Status::NotImplemented,
            "unexpected status for {}",
            entry.feature
        );
        assert!(entry
            .configs
            .values()
            .all(|config| config.fixture_ids.is_empty()));
    }

    let mut counts = (0usize, 0usize, 0usize);
    for entry in &file.entries {
        match entry.status {
            Status::NotImplemented => counts.0 += 1,
            Status::Partial => counts.1 += 1,
            Status::DiffValidated => counts.2 += 1,
        }
    }
    assert_eq!(counts, (526, 2, 1));

    assert_eq!(file.provenance.reference_version, "7.1.2-38");
    assert_eq!(
        file.provenance.commit_sha,
        "66f4398441a0cdc08324962a98b0c472f7df0cee"
    );
    assert_eq!(file.provenance.configs, vec!["q8", "q16", "q16-hdri"]);
    assert_eq!(
        file.provenance.command,
        "bash harness/scripts/gen_coverage.sh"
    );

    let mut keys = std::collections::BTreeSet::new();
    for e in &file.entries {
        assert!(
            keys.insert((e.kind, e.feature.as_str())),
            "duplicate feature {}",
            e.feature
        );
    }
    // Raw JSON uses snake_case field names and status tokens.
    let text = fs::read_to_string(repo_root().join("inventory/coverage.json")).unwrap();
    assert!(text.contains("\"not_implemented\""));
    assert!(text.contains("\"partial\""));
    assert!(text.contains("\"diff_validated\""));
    assert!(text.contains("\"fixture_ids\""));
}

fn write_json<T: serde::Serialize>(path: &Path, value: &T) {
    fs::write(path, serde_json::to_string_pretty(value).unwrap() + "\n").unwrap();
}

#[test]
fn coverage_gen_cli_init_and_apply() {
    let dir = tempfile::tempdir().unwrap();
    let provenance = Provenance {
        reference_version: "7.1.2-38".into(),
        commit_sha: "66f4398441a0cdc08324962a98b0c472f7df0cee".into(),
        configs: vec!["q16".into()],
        command: "test".into(),
        reference_digest: None,
    };
    let formats_path = dir.path().join("formats.json");
    let commands_path = dir.path().join("commands.json");
    let coverage_path = dir.path().join("coverage.json");
    write_json(
        &formats_path,
        &magick_harness::inventory::FormatsFile {
            provenance: provenance.clone(),
            formats: vec![format("PNG", "rw-"), format("JPEG", "rw-")],
        },
    );
    write_json(
        &commands_path,
        &magick_harness::inventory::CommandsFile {
            provenance: provenance.clone(),
            commands: vec![command("-resize")],
        },
    );

    let bin = env!("CARGO_BIN_EXE_coverage-gen");
    let status = Command::new(bin)
        .args([
            "init",
            "--formats",
            formats_path.to_str().unwrap(),
            "--commands",
            commands_path.to_str().unwrap(),
            "--out",
            coverage_path.to_str().unwrap(),
        ])
        .status()
        .unwrap();
    assert!(status.success());

    let file: CoverageFile =
        serde_json::from_str(&fs::read_to_string(&coverage_path).unwrap()).unwrap();
    assert_eq!(file.entries.len(), 3);
    assert!(file
        .entries
        .iter()
        .all(|e| e.status == Status::NotImplemented));
    assert!(file.entries[0]
        .configs
        .values()
        .all(|c| c.fixture_ids.is_empty()));

    // Applying an incomplete report records the valid fixture id for PNG only,
    // yields Partial and leaves JPEG and the command untouched.
    let partial_report = dir.path().join("partial.json");
    write_json(&partial_report, &vec![pass(Config::Q16, "decode")]);
    let status = Command::new(bin)
        .args([
            "apply",
            "--results",
            partial_report.to_str().unwrap(),
            "--coverage",
            coverage_path.to_str().unwrap(),
        ])
        .status()
        .unwrap();
    assert!(status.success());
    let file: CoverageFile =
        serde_json::from_str(&fs::read_to_string(&coverage_path).unwrap()).unwrap();
    assert_eq!(file.entries[0].status, Status::Partial);
    assert!(file.entries[0].configs[&Config::Q8].fixture_ids.is_empty());
    assert_eq!(
        file.entries[0].configs[&Config::Q16].fixture_ids,
        vec!["decode@q16"]
    );
    assert!(file.entries[0].configs[&Config::Q16Hdri]
        .fixture_ids
        .is_empty());
    assert_eq!(file.entries[1].status, Status::NotImplemented);
    assert!(file.entries[1]
        .configs
        .values()
        .all(|c| c.fixture_ids.is_empty()));
    assert_eq!(file.entries[2].status, Status::NotImplemented);
    assert!(file.entries[2]
        .configs
        .values()
        .all(|c| c.fixture_ids.is_empty()));

    // A complete all-configs/all-variants report for PNG records every PNG
    // fixture id and promotes PNG only; JPEG stays NotImplemented.
    let full_report = dir.path().join("full.json");
    write_json(&full_report, &all_passes());
    let status = Command::new(bin)
        .args([
            "apply",
            "--results",
            full_report.to_str().unwrap(),
            "--coverage",
            coverage_path.to_str().unwrap(),
        ])
        .status()
        .unwrap();
    assert!(status.success());
    let file: CoverageFile =
        serde_json::from_str(&fs::read_to_string(&coverage_path).unwrap()).unwrap();
    assert_eq!(file.entries[0].status, Status::DiffValidated);
    for config in [Config::Q8, Config::Q16, Config::Q16Hdri] {
        assert_eq!(
            file.entries[0].configs[&config].fixture_ids,
            vec![
                format!("decode@{}", config.as_str()),
                format!("encode@{}", config.as_str())
            ]
        );
    }
    assert_eq!(file.entries[1].status, Status::NotImplemented);
    assert!(file.entries[1]
        .configs
        .values()
        .all(|c| c.fixture_ids.is_empty()));
    assert_eq!(file.entries[2].status, Status::NotImplemented);
    assert!(file.entries[2]
        .configs
        .values()
        .all(|c| c.fixture_ids.is_empty()));
}

#[test]
fn coverage_gen_cli_non_pass_and_unchecked_results_record_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let provenance = Provenance {
        reference_version: "7.1.2-38".into(),
        commit_sha: "66f4398441a0cdc08324962a98b0c472f7df0cee".into(),
        configs: vec!["q16".into()],
        command: "test".into(),
        reference_digest: None,
    };
    let formats_path = dir.path().join("formats.json");
    let commands_path = dir.path().join("commands.json");
    let coverage_path = dir.path().join("coverage.json");
    write_json(
        &formats_path,
        &magick_harness::inventory::FormatsFile {
            provenance: provenance.clone(),
            formats: vec![format("PNG", "rw-")],
        },
    );
    write_json(
        &commands_path,
        &magick_harness::inventory::CommandsFile {
            provenance,
            commands: vec![command("-resize")],
        },
    );

    let bin = env!("CARGO_BIN_EXE_coverage-gen");
    let status = Command::new(bin)
        .args([
            "init",
            "--formats",
            formats_path.to_str().unwrap(),
            "--commands",
            commands_path.to_str().unwrap(),
            "--out",
            coverage_path.to_str().unwrap(),
        ])
        .status()
        .unwrap();
    assert!(status.success());

    let report = dir.path().join("mixed.json");
    let results = vec![
        VerifiedResult {
            verdict: Verdict::Divergence("differs".into()),
            ..pass(Config::Q16, "decode")
        },
        VerifiedResult {
            sha256_checked: false,
            ..pass(Config::Q16, "encode")
        },
        VerifiedResult {
            verdict: Verdict::Unsupported("not recorded".into()),
            ..pass(Config::Q8, "decode")
        },
    ];
    write_json(&report, &results);
    let status = Command::new(bin)
        .args([
            "apply",
            "--results",
            report.to_str().unwrap(),
            "--coverage",
            coverage_path.to_str().unwrap(),
        ])
        .status()
        .unwrap();
    assert!(status.success());

    let file: CoverageFile =
        serde_json::from_str(&fs::read_to_string(&coverage_path).unwrap()).unwrap();
    assert_eq!(file.entries.len(), 2);
    for entry in &file.entries {
        assert_eq!(entry.status, Status::NotImplemented);
        assert!(entry
            .configs
            .values()
            .all(|config| config.fixture_ids.is_empty()));
    }
}
