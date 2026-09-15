use std::fs;
use std::process::Command;

use matcha_eval::{
    BenchmarkCase, Candidate, CandidateUnit, CaseMetrics, DataQuality, EngineResponse,
    ResponseStatus, write_jsonl_atomic,
};
use serde_json::Value;
use tempfile::tempdir;

fn valid_case() -> BenchmarkCase {
    BenchmarkCase {
        id: "case-1".to_owned(),
        reading: "きょうははれる".to_owned(),
        left_context: None,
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

fn successful_response() -> EngineResponse {
    EngineResponse {
        case_id: "case-1".to_owned(),
        request_id: "request-1".to_owned(),
        status: ResponseStatus::Success,
        candidates: vec![Candidate {
            text: "今日は晴れる".to_owned(),
            unit: CandidateUnit::FullText,
            score: Some(-1.0),
            boundaries: None,
            source: Some("fixture".to_owned()),
        }],
        truncated: false,
        error: None,
        duration_ns: Some(1_000),
        engine_duration_ns: Some(500),
    }
}

#[test]
fn validate_dataset_reports_the_case_count() {
    let directory = tempdir().expect("temporary directory should be created");
    let dataset_path = directory.path().join("dataset.jsonl");
    write_jsonl_atomic(&dataset_path, &[valid_case()]).expect("fixture should be written");

    let output = Command::new(env!("CARGO_BIN_EXE_matcha"))
        .args(["validate-dataset", "--dataset"])
        .arg(&dataset_path)
        .output()
        .expect("command should run");

    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "validated 1 cases\n"
    );
    assert!(output.stderr.is_empty());
}

#[test]
fn validate_dataset_fails_without_creating_output_for_invalid_input() {
    let directory = tempdir().expect("temporary directory should be created");
    let dataset_path = directory.path().join("dataset.jsonl");
    fs::write(&dataset_path, "{invalid}\n").expect("fixture should be written");

    let output = Command::new(env!("CARGO_BIN_EXE_matcha"))
        .args(["validate-dataset", "--dataset"])
        .arg(&dataset_path)
        .output()
        .expect("command should run");

    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("line 1"));
    assert!(output.stdout.is_empty());
}

#[test]
fn evaluate_writes_case_metrics_summary_and_a_hashed_manifest() {
    let directory = tempdir().expect("temporary directory should be created");
    let dataset_path = directory.path().join("dataset.jsonl");
    let responses_path = directory.path().join("responses.jsonl");
    let output_directory = directory.path().join("artifacts");
    write_jsonl_atomic(&dataset_path, &[valid_case()]).expect("dataset should be written");
    write_jsonl_atomic(&responses_path, &[successful_response()])
        .expect("response should be written");

    let output = Command::new(env!("CARGO_BIN_EXE_matcha"))
        .args(["evaluate", "--dataset"])
        .arg(&dataset_path)
        .arg("--responses")
        .arg(&responses_path)
        .arg("--output-dir")
        .arg(&output_directory)
        .args([
            "--engine-id",
            "fixture",
            "--engine-build-id",
            "fixture-build",
            "--candidate-limit",
            "5",
        ])
        .output()
        .expect("command should run");

    assert!(
        output.status.success(),
        "evaluation failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "evaluated 1 cases: top1=1.000000 recall@5=1.000000\n"
    );

    let case_metrics = fs::read_to_string(output_directory.join("case-metrics.jsonl"))
        .expect("case metrics should exist");
    let case_metrics: Value = serde_json::from_str(
        case_metrics
            .lines()
            .next()
            .expect("one metric should exist"),
    )
    .expect("metric should be JSON");
    assert_eq!(case_metrics["case_id"], "case-1");
    assert_eq!(case_metrics["top1"], true);

    let summary: Value = serde_json::from_slice(
        &fs::read(output_directory.join("summary.json")).expect("summary should exist"),
    )
    .expect("summary should be JSON");
    assert_eq!(summary["sample_count"], 1);
    assert_eq!(summary["top1_rate"], 1.0);

    let manifest: Value = serde_json::from_slice(
        &fs::read(output_directory.join("manifest.json")).expect("manifest should exist"),
    )
    .expect("manifest should be JSON");
    assert_eq!(manifest["schema_version"], 1);
    assert_eq!(manifest["engine_id"], "fixture");
    assert_eq!(manifest["engine_build_id"], "fixture-build");
    assert_eq!(manifest["candidate_limit"], 5);
    for pointer in [
        "/dataset/sha256",
        "/responses/sha256",
        "/artifacts/case_metrics_sha256",
        "/artifacts/summary_sha256",
    ] {
        assert_eq!(
            manifest
                .pointer(pointer)
                .and_then(Value::as_str)
                .map(str::len),
            Some(64),
            "missing hash at {pointer}"
        );
    }
}

#[test]
fn evaluate_rejects_missing_or_duplicate_case_responses_before_writing_artifacts() {
    let directory = tempdir().expect("temporary directory should be created");
    let dataset_path = directory.path().join("dataset.jsonl");
    let responses_path = directory.path().join("responses.jsonl");
    let output_directory = directory.path().join("artifacts");
    write_jsonl_atomic(&dataset_path, &[valid_case()]).expect("dataset should be written");
    write_jsonl_atomic(
        &responses_path,
        &[successful_response(), successful_response()],
    )
    .expect("responses should be written");

    let output = Command::new(env!("CARGO_BIN_EXE_matcha"))
        .args(["evaluate", "--dataset"])
        .arg(&dataset_path)
        .arg("--responses")
        .arg(&responses_path)
        .arg("--output-dir")
        .arg(&output_directory)
        .args([
            "--engine-id",
            "fixture",
            "--engine-build-id",
            "fixture-build",
        ])
        .output()
        .expect("command should run");

    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("duplicate response"));
    assert!(!output_directory.exists());
}

#[test]
fn import_ajimee_checks_the_pinned_hash_before_writing() {
    let directory = tempdir().expect("temporary directory should be created");
    let input = directory.path().join("evaluation_items.json");
    let output_directory = directory.path().join("imported");
    fs::write(&input, "[]\n").expect("fixture should be written");

    let output = Command::new(env!("CARGO_BIN_EXE_matcha"))
        .args(["import-ajimee", "--input"])
        .arg(&input)
        .arg("--output-dir")
        .arg(&output_directory)
        .args([
            "--repository",
            "https://github.com/azooKey/AJIMEE-Bench",
            "--revision",
            "401666cd56d1a570c2021798b64b6da4396bfd45",
            "--expected-sha256",
            "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
        ])
        .output()
        .expect("command should run");

    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("source hash mismatch"));
    assert!(!output_directory.exists());
}

#[test]
fn compare_writes_a_paired_top1_delta() {
    let directory = tempdir().expect("temporary directory should be created");
    let baseline_path = directory.path().join("baseline.jsonl");
    let candidate_path = directory.path().join("candidate.jsonl");
    let output_path = directory.path().join("comparison.json");
    let metric = |case_id: &str, top1: bool| CaseMetrics {
        case_id: case_id.to_owned(),
        top1,
        correct_rank: top1.then_some(1),
        reciprocal_rank: f64::from(u8::from(top1)),
        recall_at_k: top1,
        candidate_count: 1,
        min_cer: if top1 { 0.0 } else { 1.0 },
        failed: false,
        duration_ns: Some(1_000),
        engine_duration_ns: Some(500),
    };
    write_jsonl_atomic(
        &baseline_path,
        &[metric("case-1", true), metric("case-2", false)],
    )
    .expect("baseline should be written");
    write_jsonl_atomic(
        &candidate_path,
        &[metric("case-1", false), metric("case-2", false)],
    )
    .expect("candidate should be written");

    let output = Command::new(env!("CARGO_BIN_EXE_matcha"))
        .args(["compare", "--baseline-case-metrics"])
        .arg(&baseline_path)
        .arg("--candidate-case-metrics")
        .arg(&candidate_path)
        .arg("--output")
        .arg(&output_path)
        .output()
        .expect("command should run");

    assert!(
        output.status.success(),
        "comparison failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "compared 2 paired cases: top1 delta=-0.500000\n"
    );
    let comparison: Value =
        serde_json::from_slice(&fs::read(output_path).expect("comparison artifact should exist"))
            .expect("comparison should be JSON");
    assert_eq!(comparison["paired_count"], 2);
    assert_eq!(comparison["delta"], -0.5);
}
