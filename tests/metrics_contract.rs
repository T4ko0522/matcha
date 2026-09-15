use matcha_eval::{
    BenchmarkCase, Candidate, CandidateUnit, DataQuality, EngineResponse, ResponseStatus,
    evaluate_case,
};

fn case() -> BenchmarkCase {
    BenchmarkCase {
        id: "case-1".to_owned(),
        reading: "きょうははれる".to_owned(),
        left_context: None,
        expected: vec!["今日は晴れる".to_owned(), "きょうは晴れる".to_owned()],
        categories: vec!["general-short".to_owned()],
        quality: DataQuality::Gold,
        split: "test".to_owned(),
        source: "fixture".to_owned(),
        document_id: None,
        entity_id: None,
        gold_boundaries: None,
    }
}

fn full_text(text: &str) -> Candidate {
    Candidate {
        text: text.to_owned(),
        unit: CandidateUnit::FullText,
        score: None,
        boundaries: None,
        source: None,
    }
}

#[test]
fn metrics_use_first_unique_full_text_candidate_rank() {
    let response = EngineResponse {
        case_id: "case-1".to_owned(),
        request_id: "request-1".to_owned(),
        status: ResponseStatus::Success,
        candidates: vec![
            full_text("今日わ晴れる"),
            full_text("今日わ晴れる"),
            Candidate {
                text: "今日は".to_owned(),
                unit: CandidateUnit::Segment,
                score: None,
                boundaries: Some(vec![3]),
                source: None,
            },
            full_text("今日は晴れる"),
        ],
        truncated: false,
        error: None,
        duration_ns: Some(10_000),
        engine_duration_ns: Some(5_000),
    };

    let metrics = evaluate_case(&case(), &response, 5).expect("matching case IDs");

    assert!(!metrics.top1);
    assert_eq!(metrics.correct_rank, Some(2));
    assert!((metrics.reciprocal_rank - 0.5).abs() < f64::EPSILON);
    assert!(metrics.recall_at_k);
    assert_eq!(metrics.candidate_count, 2);
    assert!((metrics.min_cer - 1.0 / 6.0).abs() < f64::EPSILON);
}

#[test]
fn timeout_is_a_failed_attempt_instead_of_a_missing_sample() {
    let response = EngineResponse {
        case_id: "case-1".to_owned(),
        request_id: "request-1".to_owned(),
        status: ResponseStatus::Timeout,
        candidates: vec![],
        truncated: true,
        error: Some("deadline exceeded".to_owned()),
        duration_ns: Some(50_000_000),
        engine_duration_ns: None,
    };

    let metrics = evaluate_case(&case(), &response, 5).expect("matching case IDs");

    assert!(!metrics.top1);
    assert_eq!(metrics.correct_rank, None);
    assert!(metrics.reciprocal_rank.abs() < f64::EPSILON);
    assert!(!metrics.recall_at_k);
    assert!(metrics.failed);
}

#[test]
fn mismatched_case_ids_are_rejected() {
    let response = EngineResponse {
        case_id: "another-case".to_owned(),
        request_id: "request-1".to_owned(),
        status: ResponseStatus::Success,
        candidates: vec![full_text("今日は晴れる")],
        truncated: false,
        error: None,
        duration_ns: None,
        engine_duration_ns: None,
    };

    let error = evaluate_case(&case(), &response, 5).expect_err("IDs must match");

    assert_eq!(
        error.to_string(),
        "response case id another-case does not match case case-1"
    );
}

#[test]
fn reciprocal_rank_is_zero_when_the_answer_is_beyond_k() {
    let response = EngineResponse {
        case_id: "case-1".to_owned(),
        request_id: "request-1".to_owned(),
        status: ResponseStatus::Success,
        candidates: vec![
            full_text("今日わ晴れる"),
            full_text("きょうわ晴れる"),
            full_text("今日は晴れる"),
        ],
        truncated: false,
        error: None,
        duration_ns: None,
        engine_duration_ns: None,
    };

    let metrics = evaluate_case(&case(), &response, 2).expect("response should evaluate");

    assert_eq!(metrics.correct_rank, Some(3));
    assert!(metrics.reciprocal_rank.abs() < f64::EPSILON);
    assert!(!metrics.recall_at_k);
}
