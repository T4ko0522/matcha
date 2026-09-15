use matcha_eval::{BenchmarkCase, Candidate, CandidateUnit, DataQuality, Dataset};

fn valid_case(id: &str) -> BenchmarkCase {
    BenchmarkCase {
        id: id.to_owned(),
        reading: "きょうははれる".to_owned(),
        left_context: Some("天気予報では".to_owned()),
        expected: vec!["今日は晴れる".to_owned()],
        categories: vec!["general-short".to_owned()],
        quality: DataQuality::Gold,
        split: "test".to_owned(),
        source: "fixture".to_owned(),
        document_id: Some("doc-1".to_owned()),
        entity_id: None,
        gold_boundaries: None,
    }
}

#[test]
fn dataset_accepts_unique_valid_cases() {
    let dataset = Dataset::new(vec![valid_case("case-1"), valid_case("case-2")]);

    assert!(dataset.is_ok());
}

#[test]
fn dataset_rejects_duplicate_case_ids() {
    let error = Dataset::new(vec![valid_case("case-1"), valid_case("case-1")])
        .expect_err("duplicate IDs must be rejected");

    assert_eq!(error.to_string(), "duplicate case id: case-1");
}

#[test]
fn dataset_rejects_cases_without_expected_outputs() {
    let mut case = valid_case("case-1");
    case.expected.clear();

    let error = Dataset::new(vec![case]).expect_err("an answer is required");

    assert_eq!(error.to_string(), "case case-1 has no expected output");
}

#[test]
fn candidates_keep_engine_order_and_explicit_unit() {
    let candidate = Candidate {
        text: "今日は晴れる".to_owned(),
        unit: CandidateUnit::FullText,
        score: Some(-1.25),
        boundaries: None,
        source: Some("dictionary".to_owned()),
    };

    assert_eq!(candidate.unit, CandidateUnit::FullText);
    assert_eq!(candidate.score, Some(-1.25));
}

#[test]
fn dataset_rejects_empty_readings() {
    let mut case = valid_case("case-1");
    case.reading.clear();

    let error = Dataset::new(vec![case]).expect_err("reading is required");

    assert_eq!(error.to_string(), "case case-1 has an empty reading");
}

#[test]
fn dataset_rejects_invalid_gold_boundaries() {
    let mut case = valid_case("case-1");
    case.gold_boundaries = Some(vec![3, 3, 99]);

    let error = Dataset::new(vec![case]).expect_err("boundaries must increase within reading");

    assert_eq!(error.to_string(), "case case-1 has invalid gold boundaries");
}

#[test]
fn dataset_rejects_unknown_splits() {
    let mut case = valid_case("case-1");
    case.split = "sometimes".to_owned();

    let error = Dataset::new(vec![case]).expect_err("split must be fixed");

    assert_eq!(
        error.to_string(),
        "case case-1 has unknown split: sometimes"
    );
}
