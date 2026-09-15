use matcha_eval::{
    AggregateMetrics, CaseMetrics, GateCriteria, GateResult, aggregate_metrics, paired_top1_delta,
};

#[allow(clippy::too_many_arguments)]
fn metrics(
    case_id: &str,
    top1: bool,
    correct_rank: Option<usize>,
    reciprocal_rank: f64,
    recall_at_k: bool,
    min_cer: f64,
    failed: bool,
    duration_ns: Option<u64>,
) -> CaseMetrics {
    CaseMetrics {
        case_id: case_id.to_owned(),
        top1,
        correct_rank,
        reciprocal_rank,
        recall_at_k,
        candidate_count: usize::from(correct_rank.is_some()),
        min_cer,
        failed,
        duration_ns,
        engine_duration_ns: duration_ns.map(|duration| duration / 2),
    }
}

fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-12,
        "expected {expected}, got {actual}"
    );
}

fn gate_criteria() -> GateCriteria {
    GateCriteria {
        minimum_samples: 3,
        minimum_top1: 0.5,
        minimum_recall_at_k: 0.5,
        minimum_mrr: 0.5,
        maximum_mean_cer: 0.5,
        maximum_latency_p95_ns: 100,
    }
}

#[test]
fn aggregates_case_metrics_and_uses_nearest_rank_latency() {
    let cases = vec![
        metrics("case-1", true, Some(1), 1.0, true, 0.0, false, Some(100)),
        metrics("case-2", false, Some(2), 0.5, true, 0.25, false, Some(20)),
        metrics("case-3", false, None, 0.0, false, 0.5, false, None),
        // Failed attempts remain samples, and a measured failed attempt remains
        // part of the latency population.
        metrics("case-4", false, None, 0.0, false, 1.0, true, Some(40)),
        metrics("case-5", false, None, 0.0, false, 1.0, true, Some(80)),
    ];

    let aggregate: AggregateMetrics = aggregate_metrics(&cases);

    assert_eq!(aggregate.sample_count, 5);
    assert_eq!(aggregate.failure_count, 2);
    assert_close(aggregate.top1_rate.expect("top-1 is defined"), 0.2);
    assert_close(
        aggregate.recall_at_k_rate.expect("recall@K is defined"),
        0.4,
    );
    assert_close(aggregate.mrr.expect("MRR is defined"), 0.3);
    assert_close(aggregate.mean_cer.expect("CER is defined"), 0.55);

    assert_eq!(aggregate.missing_duration_count, 1);
    // Durations are [20, 40, 80, 100]. Nearest-rank p50 is the second
    // element; p95 and p99 both select the fourth element.
    assert_eq!(aggregate.latency_p50_ns, Some(40));
    assert_eq!(aggregate.latency_p95_ns, Some(100));
    assert_eq!(aggregate.latency_p99_ns, Some(100));
    assert_eq!(aggregate.engine_latency_p50_ns, Some(20));
    assert_eq!(aggregate.engine_latency_p95_ns, Some(50));
    assert_eq!(aggregate.engine_latency_p99_ns, Some(50));
}

#[test]
fn empty_or_under_sampled_metrics_hold_instead_of_passing() {
    let criteria = gate_criteria();
    let empty = aggregate_metrics(&[]);

    assert_eq!(empty.sample_count, 0);
    assert_eq!(empty.top1_rate, None);
    assert_eq!(empty.recall_at_k_rate, None);
    assert_eq!(empty.mrr, None);
    assert_eq!(empty.mean_cer, None);
    assert_eq!(empty.latency_p95_ns, None);
    assert_eq!(
        matcha_eval::evaluate_gate(&empty, &criteria),
        GateResult::Hold
    );

    let too_small = aggregate_metrics(&[
        metrics("case-1", true, Some(1), 1.0, true, 0.0, false, Some(10)),
        metrics("case-2", true, Some(1), 1.0, true, 0.0, false, Some(10)),
    ]);

    assert_eq!(too_small.sample_count, 2);
    assert_eq!(
        matcha_eval::evaluate_gate(&too_small, &criteria),
        GateResult::Hold
    );
}

#[test]
fn gate_reports_fail_only_after_complete_metrics_violate_a_threshold() {
    let criteria = gate_criteria();
    let passing = aggregate_metrics(&[
        metrics("case-1", true, Some(1), 1.0, true, 0.0, false, Some(10)),
        metrics("case-2", true, Some(1), 1.0, true, 0.0, false, Some(20)),
        metrics("case-3", false, Some(2), 0.5, false, 0.5, false, Some(30)),
    ]);
    assert_eq!(
        matcha_eval::evaluate_gate(&passing, &criteria),
        GateResult::Pass
    );

    let failing = aggregate_metrics(&[
        metrics("case-1", false, None, 0.0, false, 1.0, false, Some(10)),
        metrics("case-2", false, None, 0.0, false, 1.0, false, Some(20)),
        metrics("case-3", true, Some(1), 1.0, true, 0.0, false, Some(200)),
    ]);
    assert_eq!(
        matcha_eval::evaluate_gate(&failing, &criteria),
        GateResult::Fail
    );
}

#[test]
fn paired_top1_delta_pairs_by_case_id_and_rejects_unmatched_inputs() {
    let baseline = vec![
        metrics("case-a", true, Some(1), 1.0, true, 0.0, false, Some(10)),
        metrics("case-b", false, None, 0.0, false, 1.0, false, Some(10)),
        metrics("case-c", false, None, 0.0, false, 1.0, false, Some(10)),
        metrics("case-d", false, None, 0.0, false, 1.0, false, Some(10)),
    ];
    // The order differs deliberately: case IDs, rather than positions, define
    // the pair. Candidate top-1 is 2/4 versus baseline 1/4, so delta is +0.25.
    let candidate = vec![
        metrics("case-c", true, Some(1), 1.0, true, 0.0, false, Some(10)),
        metrics("case-a", false, None, 0.0, false, 1.0, false, Some(10)),
        metrics("case-d", false, None, 0.0, false, 1.0, false, Some(10)),
        metrics("case-b", true, Some(1), 1.0, true, 0.0, false, Some(10)),
    ];

    let delta = paired_top1_delta(&baseline, &candidate).expect("case IDs match");

    assert_eq!(delta.paired_count, 4);
    assert_close(delta.baseline_top1_rate, 0.25);
    assert_close(delta.candidate_top1_rate, 0.5);
    assert_close(delta.delta, 0.25);
    let ci = delta
        .bootstrap_ci_95
        .expect("a paired comparison exposes its bootstrap CI");
    assert!(ci.lower <= ci.upper);
    assert!(ci.lower <= delta.delta && delta.delta <= ci.upper);

    let mut mismatched = candidate;
    mismatched[0].case_id = "case-missing".to_owned();
    assert!(
        paired_top1_delta(&baseline, &mismatched).is_err(),
        "unmatched case IDs must not be compared as pairs"
    );
}
