use std::fs;
use std::process::Command;

use matcha_eval::{
    BenchmarkCase, CaseMetrics, DataQuality, SelectiveConfig, SelectiveFeature, SelectiveGate,
    SelectiveOperator, SelectiveRule, SelectiveThreshold, evaluate_selective_zenzai,
    selective_split_for_case, write_json_atomic, write_jsonl_atomic,
};
use serde_json::Value;
use tempfile::tempdir;

fn case(id: &str, reading: &str, context: bool, family: Option<&str>) -> BenchmarkCase {
    BenchmarkCase {
        id: id.to_owned(),
        reading: reading.to_owned(),
        left_context: context.then(|| "前文".to_owned()),
        expected: vec!["正解".to_owned()],
        categories: vec!["fixture".to_owned()],
        quality: DataQuality::Gold,
        split: "ignored".to_owned(),
        source: "fixture".to_owned(),
        document_id: family.map(str::to_owned),
        entity_id: None,
        gold_boundaries: None,
    }
}

fn metric(id: &str, top1: bool, candidates: usize, duration_ms: u64) -> CaseMetrics {
    CaseMetrics {
        case_id: id.to_owned(),
        top1,
        correct_rank: top1.then_some(1),
        reciprocal_rank: f64::from(u8::from(top1)),
        recall_at_k: top1,
        candidate_count: candidates,
        min_cer: f64::from(u8::from(!top1)),
        failed: false,
        duration_ns: Some(duration_ms * 1_000_000),
        engine_duration_ns: Some(duration_ms * 1_000_000),
    }
}

fn rule(feature: SelectiveFeature, operator: SelectiveOperator, threshold: u64) -> SelectiveRule {
    SelectiveRule {
        feature,
        operator,
        threshold: SelectiveThreshold::Integer(threshold),
    }
}

fn config(rules: Vec<SelectiveRule>) -> SelectiveConfig {
    SelectiveConfig {
        schema_version: 1,
        split_schema_version: 1,
        seed: "selective-contract-v1".to_owned(),
        bucket_count: 2,
        dev_bucket_count: 1,
        reference_top1_rate: 0.5,
        reference_engine_p95_ns: 5_000_000,
        maximum_engine_p95_delta_ns: 45_000_000,
        maximum_engine_p95_ns: 50_000_000,
        maximum_engine_p99_ns: 100_000_000,
        rules,
        oracle_call_budgets: vec![0.0, 0.5, 1.0],
    }
}

fn ids_for_each_split() -> (String, String) {
    let cfg = config(vec![]);
    let mut dev = None;
    let mut test = None;
    for index in 0..10_000 {
        let id = format!("case-{index}");
        let candidate = case(&id, "かな", false, None);
        match selective_split_for_case(&candidate, &cfg).expect("valid split") {
            matcha_eval::SelectiveSplit::Dev => dev.get_or_insert(id),
            matcha_eval::SelectiveSplit::Test => test.get_or_insert(id),
        };
        if dev.is_some() && test.is_some() {
            break;
        }
    }
    (dev.expect("dev id"), test.expect("test id"))
}

#[test]
fn family_split_is_stable_and_keeps_a_document_together() {
    let cfg = config(vec![]);
    let first = case("a", "あ", false, Some("document-1"));
    let second = case("b", "い", true, Some("document-1"));
    assert_eq!(
        selective_split_for_case(&first, &cfg).unwrap(),
        selective_split_for_case(&second, &cfg).unwrap()
    );
    assert_eq!(
        selective_split_for_case(&first, &cfg).unwrap(),
        selective_split_for_case(&first, &cfg).unwrap()
    );
}

#[test]
fn selects_on_dev_only_and_uses_canonical_rule_tie_break() {
    let (dev_id, test_id) = ids_for_each_split();
    let cases = vec![
        case(&dev_id, "abcdef", true, None),
        case(&test_id, "x", false, None),
    ];
    let classical = vec![metric(&dev_id, false, 4, 5), metric(&test_id, false, 1, 5)];
    let ai = vec![metric(&dev_id, true, 4, 20), metric(&test_id, true, 1, 20)];
    let broad = rule(
        SelectiveFeature::ReadingLength,
        SelectiveOperator::GreaterThanOrEqual,
        1,
    );
    let narrow = rule(
        SelectiveFeature::ReadingLength,
        SelectiveOperator::GreaterThanOrEqual,
        6,
    );

    let result = evaluate_selective_zenzai(
        &cases,
        &classical,
        &ai,
        &config(vec![narrow.clone(), broad]),
    )
    .unwrap();

    // Both rules are identical on dev. Canonical threshold order wins, regardless of config order.
    assert_eq!(
        result.selected_rule,
        Some(rule(
            SelectiveFeature::ReadingLength,
            SelectiveOperator::GreaterThanOrEqual,
            1,
        ))
    );
    assert!((result.dev.combined.top1_rate - 1.0).abs() < f64::EPSILON);
    assert!((result.test.combined.top1_rate - 1.0).abs() < f64::EPSILON);
    assert_eq!(result.test.combined.ai_call_count, 1);

    let mut changed_test_ai = ai;
    changed_test_ai[1].top1 = false;
    assert_eq!(
        evaluate_selective_zenzai(
            &cases,
            &classical,
            &changed_test_ai,
            &config(vec![
                narrow,
                rule(
                    SelectiveFeature::ReadingLength,
                    SelectiveOperator::GreaterThanOrEqual,
                    1,
                )
            ])
        )
        .unwrap()
        .selected_rule,
        result.selected_rule
    );
}

#[test]
fn combines_selected_latency_with_nearest_rank_and_applies_test_gate() {
    let cfg = config(vec![SelectiveRule {
        feature: SelectiveFeature::HasLeftContext,
        operator: SelectiveOperator::Equal,
        threshold: SelectiveThreshold::Boolean(true),
    }]);
    let mut cases = Vec::new();
    let mut classical = Vec::new();
    let mut ai = Vec::new();
    for index in 0..500 {
        let id = format!("latency-{index}");
        let item = case(&id, "かな", true, None);
        let is_dev =
            selective_split_for_case(&item, &cfg).unwrap() == matcha_eval::SelectiveSplit::Dev;
        cases.push(item);
        classical.push(metric(&id, false, 2, 5));
        ai.push(metric(&id, true, 2, if is_dev { 40 } else { 45 }));
    }
    let result = evaluate_selective_zenzai(&cases, &classical, &ai, &cfg).unwrap();
    assert_eq!(result.dev.combined.engine_latency_p95_ns, 40_000_000);
    assert_eq!(result.dev.combined.engine_latency_p99_ns, 40_000_000);
    assert_eq!(result.test.combined.engine_latency_p95_ns, 45_000_000);
    assert_eq!(result.gate, SelectiveGate::Pass);
}

#[test]
fn applies_the_relative_p95_limit_on_test() {
    let mut cfg = config(vec![SelectiveRule {
        feature: SelectiveFeature::HasLeftContext,
        operator: SelectiveOperator::Equal,
        threshold: SelectiveThreshold::Boolean(true),
    }]);
    cfg.maximum_engine_p95_delta_ns = 35_000_000;
    let mut cases = Vec::new();
    let mut classical = Vec::new();
    let mut ai = Vec::new();
    for index in 0..500 {
        let id = format!("relative-latency-{index}");
        let item = case(&id, "かな", true, None);
        let is_dev =
            selective_split_for_case(&item, &cfg).unwrap() == matcha_eval::SelectiveSplit::Dev;
        cases.push(item);
        classical.push(metric(&id, false, 2, 5));
        ai.push(metric(&id, true, 2, if is_dev { 40 } else { 45 }));
    }
    let result = evaluate_selective_zenzai(&cases, &classical, &ai, &cfg).unwrap();
    assert_eq!(result.dev.combined.engine_latency_p95_ns, 40_000_000);
    assert_eq!(result.test.combined.engine_latency_p95_ns, 45_000_000);
    assert_eq!(result.gate, SelectiveGate::Fail);
}

#[test]
fn reports_no_selected_rule_when_classical_latency_already_exceeds_the_limit() {
    let (dev_id, test_id) = ids_for_each_split();
    let cases = vec![
        case(&dev_id, "かな", false, None),
        case(&test_id, "かな", false, None),
    ];
    let classical = vec![
        metric(&dev_id, false, 2, 30),
        metric(&test_id, false, 2, 30),
    ];
    let ai = vec![metric(&dev_id, true, 2, 40), metric(&test_id, true, 2, 40)];
    let mut cfg = config(vec![rule(
        SelectiveFeature::ReadingLength,
        SelectiveOperator::GreaterThanOrEqual,
        1,
    )]);
    cfg.maximum_engine_p95_delta_ns = 20_000_000;

    let result = evaluate_selective_zenzai(&cases, &classical, &ai, &cfg).unwrap();
    assert_eq!(result.selected_rule, None);
    assert_eq!(result.dev.combined.ai_call_count, 0);
    assert_eq!(result.test.combined.ai_call_count, 0);
    assert_eq!(result.gate, SelectiveGate::Fail);
}

#[test]
fn empty_left_context_is_treated_as_absent() {
    let cfg = config(vec![SelectiveRule {
        feature: SelectiveFeature::HasLeftContext,
        operator: SelectiveOperator::Equal,
        threshold: SelectiveThreshold::Boolean(true),
    }]);
    let mut cases = Vec::new();
    let mut classical = Vec::new();
    let mut ai = Vec::new();
    for index in 0..200 {
        let id = format!("context-presence-{index}");
        let mut item = case(&id, "かな", true, None);
        if index % 2 == 0 {
            item.left_context = Some(String::new());
        }
        cases.push(item);
        classical.push(metric(&id, false, 2, 5));
        ai.push(metric(&id, true, 2, 20));
    }
    let result = evaluate_selective_zenzai(&cases, &classical, &ai, &cfg).unwrap();
    assert_eq!(
        result.dev.combined.ai_call_count + result.test.combined.ai_call_count,
        100
    );
}

#[test]
fn oracle_reports_gold_upper_bound_by_budget_without_selecting_the_rule() {
    let (dev_id, test_id) = ids_for_each_split();
    let cases = vec![
        case(&dev_id, "かな", false, None),
        case(&test_id, "かな", false, None),
    ];
    let classical = vec![metric(&dev_id, false, 2, 5), metric(&test_id, false, 2, 5)];
    let ai = vec![metric(&dev_id, true, 2, 20), metric(&test_id, true, 2, 20)];
    let cfg = config(vec![rule(
        SelectiveFeature::CandidateCount,
        SelectiveOperator::GreaterThanOrEqual,
        99,
    )]);
    let result = evaluate_selective_zenzai(&cases, &classical, &ai, &cfg).unwrap();
    assert_eq!(result.selected_rule, Some(cfg.rules[0].clone()));
    assert!(result.test.oracle[0].top1_rate.abs() < f64::EPSILON);
    assert_eq!(result.test.oracle[1].ai_call_count, 0);
    assert!((result.test.oracle[2].top1_rate - 1.0).abs() < f64::EPSILON);
    assert_eq!(result.test.oracle[2].ai_call_count, 1);
}

#[test]
fn rejects_mismatched_inputs_and_feature_types() {
    let (dev_id, _) = ids_for_each_split();
    let cases = vec![case(&dev_id, "かな", false, None)];
    let bad = config(vec![SelectiveRule {
        feature: SelectiveFeature::HasLeftContext,
        operator: SelectiveOperator::GreaterThanOrEqual,
        threshold: SelectiveThreshold::Integer(1),
    }]);
    assert!(
        evaluate_selective_zenzai(
            &cases,
            &[metric(&dev_id, false, 1, 1)],
            &[metric("other", true, 1, 2)],
            &bad,
        )
        .is_err()
    );
}

#[test]
fn cli_writes_one_atomic_hashed_artifact() {
    let directory = tempdir().unwrap();
    let (dev_id, test_id) = ids_for_each_split();
    let mut dev_case = case(&dev_id, "かな", true, None);
    let mut test_case = case(&test_id, "かな", true, None);
    // Match the fixture config's split seed instead of the production config.
    dev_case.source = "fixture".to_owned();
    test_case.source = "fixture".to_owned();
    dev_case.split = "test".to_owned();
    test_case.split = "test".to_owned();
    let cases = vec![dev_case, test_case];
    let classical = vec![metric(&dev_id, false, 2, 5), metric(&test_id, false, 2, 5)];
    let ai = vec![metric(&dev_id, true, 2, 20), metric(&test_id, true, 2, 20)];
    let cfg = config(vec![SelectiveRule {
        feature: SelectiveFeature::HasLeftContext,
        operator: SelectiveOperator::Equal,
        threshold: SelectiveThreshold::Boolean(true),
    }]);
    let dataset_path = directory.path().join("dataset.jsonl");
    let classical_path = directory.path().join("classical.jsonl");
    let ai_path = directory.path().join("ai.jsonl");
    let config_path = directory.path().join("config.json");
    let output_path = directory.path().join("result.json");
    write_jsonl_atomic(&dataset_path, &cases).unwrap();
    write_jsonl_atomic(&classical_path, &classical).unwrap();
    write_jsonl_atomic(&ai_path, &ai).unwrap();
    write_json_atomic(&config_path, &cfg).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_matcha"))
        .args(["evaluate-selective-zenzai", "--dataset"])
        .arg(&dataset_path)
        .arg("--classical-case-metrics")
        .arg(&classical_path)
        .arg("--ai-case-metrics")
        .arg(&ai_path)
        .arg("--config")
        .arg(&config_path)
        .arg("--output")
        .arg(&output_path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let artifact: Value = serde_json::from_slice(&fs::read(output_path).unwrap()).unwrap();
    assert_eq!(artifact["schema_version"], 1);
    assert_eq!(artifact["evaluation"]["gate"], "pass");
    assert_eq!(
        artifact["inputs"]["dataset_sha256"].as_str().map(str::len),
        Some(64)
    );
}
