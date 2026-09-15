use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::CaseMetrics;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct AggregateMetrics {
    pub sample_count: usize,
    pub failure_count: usize,
    pub top1_rate: Option<f64>,
    pub recall_at_k_rate: Option<f64>,
    pub mrr: Option<f64>,
    pub mean_cer: Option<f64>,
    pub missing_duration_count: usize,
    pub latency_p50_ns: Option<u64>,
    pub latency_p95_ns: Option<u64>,
    pub latency_p99_ns: Option<u64>,
    pub missing_engine_duration_count: usize,
    pub engine_latency_p50_ns: Option<u64>,
    pub engine_latency_p95_ns: Option<u64>,
    pub engine_latency_p99_ns: Option<u64>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct GateCriteria {
    pub minimum_samples: usize,
    pub minimum_top1: f64,
    pub minimum_recall_at_k: f64,
    pub minimum_mrr: f64,
    pub maximum_mean_cer: f64,
    pub maximum_latency_p95_ns: u64,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum GateResult {
    Pass,
    Fail,
    Hold,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct ConfidenceInterval {
    pub lower: f64,
    pub upper: f64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct PairedTop1Delta {
    pub paired_count: usize,
    pub baseline_top1_rate: f64,
    pub candidate_top1_rate: f64,
    pub delta: f64,
    pub bootstrap_ci_95: Option<ConfidenceInterval>,
}

#[derive(Debug, Error, Eq, PartialEq)]
pub enum ComparisonError {
    #[error("duplicate case id in {side}: {case_id}")]
    DuplicateCaseId { side: &'static str, case_id: String },
    #[error("paired inputs contain different case IDs")]
    CaseIdMismatch,
}

#[must_use]
pub fn aggregate_metrics(cases: &[CaseMetrics]) -> AggregateMetrics {
    let sample_count = cases.len();
    let denominator = u32::try_from(sample_count)
        .ok()
        .filter(|count| *count > 0)
        .map(f64::from);
    let rate = |count: usize| {
        denominator.and_then(|total| {
            u32::try_from(count)
                .ok()
                .map(|value| f64::from(value) / total)
        })
    };

    let mut durations = cases
        .iter()
        .filter_map(|metrics| metrics.duration_ns)
        .collect::<Vec<_>>();
    durations.sort_unstable();
    let mut engine_durations = cases
        .iter()
        .filter_map(|metrics| metrics.engine_duration_ns)
        .collect::<Vec<_>>();
    engine_durations.sort_unstable();

    AggregateMetrics {
        sample_count,
        failure_count: cases.iter().filter(|metrics| metrics.failed).count(),
        top1_rate: rate(cases.iter().filter(|metrics| metrics.top1).count()),
        recall_at_k_rate: rate(cases.iter().filter(|metrics| metrics.recall_at_k).count()),
        mrr: mean(cases.iter().map(|metrics| metrics.reciprocal_rank)),
        mean_cer: mean(cases.iter().map(|metrics| metrics.min_cer)),
        missing_duration_count: cases
            .iter()
            .filter(|metrics| metrics.duration_ns.is_none())
            .count(),
        latency_p50_ns: nearest_rank(&durations, 50),
        latency_p95_ns: nearest_rank(&durations, 95),
        latency_p99_ns: nearest_rank(&durations, 99),
        missing_engine_duration_count: cases
            .iter()
            .filter(|metrics| metrics.engine_duration_ns.is_none())
            .count(),
        engine_latency_p50_ns: nearest_rank(&engine_durations, 50),
        engine_latency_p95_ns: nearest_rank(&engine_durations, 95),
        engine_latency_p99_ns: nearest_rank(&engine_durations, 99),
    }
}

#[must_use]
pub fn evaluate_gate(metrics: &AggregateMetrics, criteria: &GateCriteria) -> GateResult {
    if metrics.sample_count < criteria.minimum_samples {
        return GateResult::Hold;
    }

    let (Some(top1), Some(recall), Some(mrr), Some(cer), Some(p95)) = (
        metrics.top1_rate,
        metrics.recall_at_k_rate,
        metrics.mrr,
        metrics.mean_cer,
        metrics.latency_p95_ns,
    ) else {
        return GateResult::Hold;
    };

    if top1 < criteria.minimum_top1
        || recall < criteria.minimum_recall_at_k
        || mrr < criteria.minimum_mrr
        || cer > criteria.maximum_mean_cer
        || p95 > criteria.maximum_latency_p95_ns
    {
        GateResult::Fail
    } else {
        GateResult::Pass
    }
}

/// Computes a deterministic paired bootstrap interval for the Top-1 rate delta.
///
/// # Errors
///
/// Returns an error for duplicate IDs or when the two inputs contain different IDs.
pub fn paired_top1_delta(
    baseline: &[CaseMetrics],
    candidate: &[CaseMetrics],
) -> Result<PairedTop1Delta, ComparisonError> {
    let baseline = index_by_id(baseline, "baseline")?;
    let candidate = index_by_id(candidate, "candidate")?;
    if baseline.keys().collect::<HashSet<_>>() != candidate.keys().collect::<HashSet<_>>() {
        return Err(ComparisonError::CaseIdMismatch);
    }

    let mut ids = baseline.keys().copied().collect::<Vec<_>>();
    ids.sort_unstable();
    let differences = ids
        .iter()
        .map(|id| {
            f64::from(u8::from(candidate[*id].top1)) - f64::from(u8::from(baseline[*id].top1))
        })
        .collect::<Vec<_>>();
    let paired_count = differences.len();
    let baseline_top1_rate = mean(
        baseline
            .values()
            .map(|metrics| f64::from(u8::from(metrics.top1))),
    )
    .unwrap_or(0.0);
    let candidate_top1_rate = mean(
        candidate
            .values()
            .map(|metrics| f64::from(u8::from(metrics.top1))),
    )
    .unwrap_or(0.0);
    let delta = candidate_top1_rate - baseline_top1_rate;

    Ok(PairedTop1Delta {
        paired_count,
        baseline_top1_rate,
        candidate_top1_rate,
        delta,
        bootstrap_ci_95: bootstrap_interval(&differences),
    })
}

fn index_by_id<'a>(
    cases: &'a [CaseMetrics],
    side: &'static str,
) -> Result<HashMap<&'a str, &'a CaseMetrics>, ComparisonError> {
    let mut indexed = HashMap::with_capacity(cases.len());
    for metrics in cases {
        if indexed.insert(metrics.case_id.as_str(), metrics).is_some() {
            return Err(ComparisonError::DuplicateCaseId {
                side,
                case_id: metrics.case_id.clone(),
            });
        }
    }
    Ok(indexed)
}

fn mean(values: impl Iterator<Item = f64>) -> Option<f64> {
    let (sum, count) = values.fold((0.0, 0_u32), |(sum, count), value| {
        (sum + value, count.saturating_add(1))
    });
    (count > 0).then(|| sum / f64::from(count))
}

fn nearest_rank(sorted: &[u64], percentile: usize) -> Option<u64> {
    if sorted.is_empty() {
        return None;
    }
    let rank = sorted.len().saturating_mul(percentile).div_ceil(100);
    sorted.get(rank.saturating_sub(1)).copied()
}

fn bootstrap_interval(differences: &[f64]) -> Option<ConfidenceInterval> {
    const SAMPLES: usize = 10_000;
    if differences.is_empty() {
        return None;
    }
    let mut state = 0x4d59_5df4_d0f3_3173_u64;
    let mut deltas = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let sum = (0..differences.len())
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                let index = usize::try_from(state % u64::try_from(differences.len()).unwrap_or(1))
                    .unwrap_or(0);
                differences[index]
            })
            .sum::<f64>();
        deltas.push(sum / f64::from(u32::try_from(differences.len()).unwrap_or(u32::MAX)));
    }
    deltas.sort_by(f64::total_cmp);
    Some(ConfidenceInterval {
        lower: deltas[SAMPLES * 25 / 1_000],
        upper: deltas[SAMPLES * 975 / 1_000],
    })
}
