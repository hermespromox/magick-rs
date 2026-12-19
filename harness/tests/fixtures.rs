use magick_harness::report::*;

#[test]
fn fixture_appends_sorts_and_dedupes() {
    let dir = tempfile::tempdir().unwrap();
    let f = FixtureRecord {
        case_id: "b".into(),
        kind: "divergence".into(),
        reference: "x".into(),
        actual_summary: "y".into(),
        status: FixtureStatus::Open,
        rationale: None,
    };
    write_fixture(dir.path(), &f).unwrap();
    let f2 = FixtureRecord {
        case_id: "a".into(),
        ..f.clone()
    };
    write_fixture(dir.path(), &f2).unwrap();
    write_fixture(dir.path(), &f).unwrap(); // duplicate ignored
    let text = std::fs::read_to_string(dir.path().join("fixtures.json")).unwrap();
    assert_eq!(text.matches("\"case_id\": \"b\"").count(), 1);
    assert!(text.find("\"a\"").unwrap() < text.find("\"b\"").unwrap());
}

#[test]
fn fixture_status_serialises_lowercase() {
    assert_eq!(
        serde_json::to_string(&FixtureStatus::Open).unwrap(),
        "\"open\""
    );
    assert_eq!(
        serde_json::to_string(&FixtureStatus::Fixed).unwrap(),
        "\"fixed\""
    );
    assert_eq!(
        serde_json::to_string(&FixtureStatus::Wontfix).unwrap(),
        "\"wontfix\""
    );
}
