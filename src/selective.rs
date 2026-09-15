use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::{BenchmarkCase, CaseMetrics};

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SelectiveFeature {
    ReadingLength,
    HasLeftContext,
    CandidateCount,
    ClassicalEngineDurationNs,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SelectiveOperator {
    LessThanOrEqual,
    GreaterThanOrEqual,
    Equal,
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(untagged)]
pub enum SelectiveThreshold {
    Boolean(bool),
    Integer(u64),
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct SelectiveRule {
    pub feature: SelectiveFeature,
    pub operator: SelectiveOperator,
    pub threshold: SelectiveThreshold,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct SelectiveConfig {
    pub schema_version: u32,
    pub split_schema_version: u32,
    pub seed: String,
    pub bucket_count: u32,
    pub dev_bucket_count: u32,
    pub reference_top1_rate: f64,
    pub reference_engine_p95_ns: u64,
    pub maximum_engine_p95_delta_ns: u64,
    pub maximum_engine_p95_ns: u64,
    pub maximum_engine_p99_ns: u64,
    pub rules: Vec<SelectiveRule>,
    pub oracle_call_budgets: Vec<f64>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SelectiveSplit {
    Dev,
    Test,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct SelectiveMetrics {
    pub sample_count: usize,
    pub top1_rate: f64,
    pub ai_call_count: usize,
    pub ai_call_rate: f64,
    pub engine_latency_p50_ns: u64,
    pub engine_latency_p95_ns: u64,
    pub engine_latency_p99_ns: u64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct OraclePoint {
    pub call_budget: f64,
    pub ai_call_count: usize,
    pub top1_rate: f64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct SelectiveSplitResult {
    pub classical_top1_rate: f64,
    pub ai_top1_rate: f64,
    pub combined: SelectiveMetrics,
    pub oracle: Vec<OraclePoint>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SelectiveGate {
    Pass,
    Fail,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct SelectiveEvaluation {
    pub schema_version: u32,
    pub split_schema_version: u32,
    pub selected_rule: Option<SelectiveRule>,
    pub dev: SelectiveSplitResult,
    pub test: SelectiveSplitResult,
    pub gate: SelectiveGate,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct SelectiveArtifactInputs {
    pub dataset_sha256: String,
    pub classical_case_metrics_sha256: String,
    pub ai_case_metrics_sha256: String,
    pub config_sha256: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct SelectiveArtifact {
    pub schema_version: u32,
    pub inputs: SelectiveArtifactInputs,
    pub config: SelectiveConfig,
    pub evaluation: SelectiveEvaluation,
}

#[derive(Debug, Error, Eq, PartialEq)]
pub enum SelectiveError {
    #[error("selective config schema version must be 1")]
    UnsupportedSchema,
    #[error("split requires 0 < dev_bucket_count < bucket_count")]
    InvalidSplit,
    #[error("rate or budget is outside 0..=1 or is not finite")]
    InvalidRate,
    #[error("no selection rules were configured")]
    NoRules,
    #[error("invalid rule feature/operator/threshold combination")]
    InvalidRule,
    #[error("duplicate case id in {input}: {case_id}")]
    DuplicateCaseId {
        input: &'static str,
        case_id: String,
    },
    #[error("dataset, classical metrics, and AI metrics contain different case IDs")]
    CaseIdMismatch,
    #[error("case {case_id} has no classical engine duration")]
    MissingClassicalDuration { case_id: String },
    #[error("case {case_id} has no AI engine duration")]
    MissingAiDuration { case_id: String },
    #[error("dev and test must both contain at least one case")]
    EmptySplit,
}

struct JoinedCase<'a> {
    case: &'a BenchmarkCase,
    classical: &'a CaseMetrics,
    ai: &'a CaseMetrics,
}

/// Assigns a case family to dev or test using a versioned SHA-256 split.
///
/// # Errors
///
/// Returns an error when the config split contract is invalid.
pub fn selective_split_for_case(
    case: &BenchmarkCase,
    config: &SelectiveConfig,
) -> Result<SelectiveSplit, SelectiveError> {
    validate_split(config)?;
    let family = case
        .document_id
        .as_deref()
        .map(|value| ("document", value))
        .or_else(|| case.entity_id.as_deref().map(|value| ("entity", value)))
        .unwrap_or(("case", case.id.as_str()));
    let mut hasher = Sha256::new();
    hash_field(&mut hasher, config.seed.as_bytes());
    hash_field(
        &mut hasher,
        config.split_schema_version.to_string().as_bytes(),
    );
    hash_field(&mut hasher, case.source.as_bytes());
    hash_field(&mut hasher, family.0.as_bytes());
    hash_field(&mut hasher, family.1.as_bytes());
    let digest = hasher.finalize();
    let mut prefix = [0_u8; 4];
    prefix.copy_from_slice(&digest[..4]);
    let bucket = u32::from_be_bytes(prefix) % config.bucket_count;
    Ok(if bucket < config.dev_bucket_count {
        SelectiveSplit::Dev
    } else {
        SelectiveSplit::Test
    })
}

/// Selects one cheap pre-inference rule on dev and evaluates it once on test.
///
/// # Errors
///
/// Returns an error for an invalid config, unmatched input cases, missing latency,
/// or an empty split. If no rule meets the dev latency constraints, the result
/// records no selected rule and keeps the classical metrics for diagnosis.
pub fn evaluate_selective_zenzai(
    cases: &[BenchmarkCase],
    classical: &[CaseMetrics],
    ai: &[CaseMetrics],
    config: &SelectiveConfig,
) -> Result<SelectiveEvaluation, SelectiveError> {
    validate_config(config)?;
    let joined = join_inputs(cases, classical, ai)?;
    let mut dev = Vec::new();
    let mut test = Vec::new();
    for item in joined {
        match selective_split_for_case(item.case, config)? {
            SelectiveSplit::Dev => dev.push(item),
            SelectiveSplit::Test => test.push(item),
        }
    }
    if dev.is_empty() || test.is_empty() {
        return Err(SelectiveError::EmptySplit);
    }

    let mut rules = config.rules.clone();
    rules.sort();
    rules.dedup();
    let mut best: Option<(SelectiveRule, SelectiveMetrics)> = None;
    for rule in rules {
        let metrics = combined_metrics(&dev, Some(&rule))?;
        if metrics.engine_latency_p95_ns > engine_p95_limit(config)
            || metrics.engine_latency_p99_ns > config.maximum_engine_p99_ns
        {
            continue;
        }
        let replace = best.as_ref().is_none_or(|(best_rule, best_metrics)| {
            metrics
                .top1_rate
                .total_cmp(&best_metrics.top1_rate)
                .then_with(|| best_metrics.ai_call_rate.total_cmp(&metrics.ai_call_rate))
                .then_with(|| best_rule.cmp(&rule))
                .is_gt()
        });
        if replace {
            best = Some((rule, metrics));
        }
    }
    let (selected_rule, dev_metrics) = match best {
        Some((rule, metrics)) => (Some(rule), metrics),
        None => (None, combined_metrics(&dev, None)?),
    };
    let test_metrics = combined_metrics(&test, selected_rule.as_ref())?;
    let dev_result = split_result(&dev, dev_metrics, config);
    let test_result = split_result(&test, test_metrics, config);
    let gate = if test_result.combined.top1_rate >= config.reference_top1_rate
        && test_result.combined.top1_rate > test_result.classical_top1_rate
        && test_result.combined.engine_latency_p95_ns <= engine_p95_limit(config)
        && test_result.combined.engine_latency_p99_ns <= config.maximum_engine_p99_ns
    {
        SelectiveGate::Pass
    } else {
        SelectiveGate::Fail
    };

    Ok(SelectiveEvaluation {
        schema_version: config.schema_version,
        split_schema_version: config.split_schema_version,
        selected_rule,
        dev: dev_result,
        test: test_result,
        gate,
    })
}

fn validate_split(config: &SelectiveConfig) -> Result<(), SelectiveError> {
    if config.schema_version != 1 || config.split_schema_version != 1 {
        return Err(SelectiveError::UnsupportedSchema);
    }
    if config.bucket_count == 0
        || config.dev_bucket_count == 0
        || config.dev_bucket_count >= config.bucket_count
    {
        return Err(SelectiveError::InvalidSplit);
    }
    Ok(())
}

fn validate_config(config: &SelectiveConfig) -> Result<(), SelectiveError> {
    validate_split(config)?;
    if !valid_rate(config.reference_top1_rate)
        || config
            .oracle_call_budgets
            .iter()
            .any(|rate| !valid_rate(*rate))
    {
        return Err(SelectiveError::InvalidRate);
    }
    if config.rules.is_empty() {
        return Err(SelectiveError::NoRules);
    }
    if config.rules.iter().any(|rule| !valid_rule(rule)) {
        return Err(SelectiveError::InvalidRule);
    }
    Ok(())
}

fn valid_rate(value: f64) -> bool {
    value.is_finite() && (0.0..=1.0).contains(&value)
}

fn valid_rule(rule: &SelectiveRule) -> bool {
    matches!(
        (&rule.feature, &rule.operator, &rule.threshold),
        (
            SelectiveFeature::HasLeftContext,
            SelectiveOperator::Equal,
            SelectiveThreshold::Boolean(_),
        ) | (
            SelectiveFeature::ReadingLength
                | SelectiveFeature::CandidateCount
                | SelectiveFeature::ClassicalEngineDurationNs,
            SelectiveOperator::LessThanOrEqual | SelectiveOperator::GreaterThanOrEqual,
            SelectiveThreshold::Integer(_),
        )
    )
}

fn join_inputs<'a>(
    cases: &'a [BenchmarkCase],
    classical: &'a [CaseMetrics],
    ai: &'a [CaseMetrics],
) -> Result<Vec<JoinedCase<'a>>, SelectiveError> {
    let case_index = index(cases.iter().map(|case| (case.id.as_str(), case)), "dataset")?;
    let classical_index = index(
        classical.iter().map(|item| (item.case_id.as_str(), item)),
        "classical",
    )?;
    let ai_index = index(ai.iter().map(|item| (item.case_id.as_str(), item)), "ai")?;
    let ids = case_index.keys().copied().collect::<HashSet<_>>();
    if ids != classical_index.keys().copied().collect() || ids != ai_index.keys().copied().collect()
    {
        return Err(SelectiveError::CaseIdMismatch);
    }
    let mut ids = ids.into_iter().collect::<Vec<_>>();
    ids.sort_unstable();
    ids.into_iter()
        .map(|id| {
            let classical = classical_index[id];
            let ai = ai_index[id];
            if classical.engine_duration_ns.is_none() {
                return Err(SelectiveError::MissingClassicalDuration {
                    case_id: id.to_owned(),
                });
            }
            if ai.engine_duration_ns.is_none() {
                return Err(SelectiveError::MissingAiDuration {
                    case_id: id.to_owned(),
                });
            }
            Ok(JoinedCase {
                case: case_index[id],
                classical,
                ai,
            })
        })
        .collect()
}

fn index<'a, T>(
    values: impl Iterator<Item = (&'a str, &'a T)>,
    input: &'static str,
) -> Result<HashMap<&'a str, &'a T>, SelectiveError> {
    let mut result = HashMap::new();
    for (id, value) in values {
        if result.insert(id, value).is_some() {
            return Err(SelectiveError::DuplicateCaseId {
                input,
                case_id: id.to_owned(),
            });
        }
    }
    Ok(result)
}

fn matches_rule(item: &JoinedCase<'_>, rule: &SelectiveRule) -> bool {
    let integer = match rule.feature {
        SelectiveFeature::ReadingLength => Some(item.case.reading.chars().count() as u64),
        SelectiveFeature::CandidateCount => Some(item.classical.candidate_count as u64),
        SelectiveFeature::ClassicalEngineDurationNs => item.classical.engine_duration_ns,
        SelectiveFeature::HasLeftContext => None,
    };
    match (&rule.operator, &rule.threshold, integer) {
        (SelectiveOperator::LessThanOrEqual, SelectiveThreshold::Integer(limit), Some(value)) => {
            value <= *limit
        }
        (
            SelectiveOperator::GreaterThanOrEqual,
            SelectiveThreshold::Integer(limit),
            Some(value),
        ) => value >= *limit,
        (SelectiveOperator::Equal, SelectiveThreshold::Boolean(expected), None) => {
            item.case
                .left_context
                .as_deref()
                .is_some_and(|context| !context.is_empty())
                == *expected
        }
        _ => false,
    }
}

fn engine_p95_limit(config: &SelectiveConfig) -> u64 {
    config.maximum_engine_p95_ns.min(
        config
            .reference_engine_p95_ns
            .saturating_add(config.maximum_engine_p95_delta_ns),
    )
}

fn combined_metrics(
    items: &[JoinedCase<'_>],
    rule: Option<&SelectiveRule>,
) -> Result<SelectiveMetrics, SelectiveError> {
    let mut top1 = 0;
    let mut ai_calls = 0;
    let mut durations = Vec::with_capacity(items.len());
    for item in items {
        let use_ai = rule.is_some_and(|rule| matches_rule(item, rule));
        let metric = if use_ai { item.ai } else { item.classical };
        top1 += usize::from(metric.top1);
        ai_calls += usize::from(use_ai);
        durations.push(metric.engine_duration_ns.ok_or_else(|| {
            if use_ai {
                SelectiveError::MissingAiDuration {
                    case_id: item.case.id.clone(),
                }
            } else {
                SelectiveError::MissingClassicalDuration {
                    case_id: item.case.id.clone(),
                }
            }
        })?);
    }
    durations.sort_unstable();
    let count = items.len();
    Ok(SelectiveMetrics {
        sample_count: count,
        top1_rate: ratio(top1, count),
        ai_call_count: ai_calls,
        ai_call_rate: ratio(ai_calls, count),
        engine_latency_p50_ns: nearest_rank(&durations, 50),
        engine_latency_p95_ns: nearest_rank(&durations, 95),
        engine_latency_p99_ns: nearest_rank(&durations, 99),
    })
}

fn split_result(
    items: &[JoinedCase<'_>],
    combined: SelectiveMetrics,
    config: &SelectiveConfig,
) -> SelectiveSplitResult {
    let count = items.len();
    SelectiveSplitResult {
        classical_top1_rate: ratio(
            items.iter().filter(|item| item.classical.top1).count(),
            count,
        ),
        ai_top1_rate: ratio(items.iter().filter(|item| item.ai.top1).count(), count),
        combined,
        oracle: oracle(items, &config.oracle_call_budgets),
    }
}

fn oracle(items: &[JoinedCase<'_>], budgets: &[f64]) -> Vec<OraclePoint> {
    let classical_correct = items.iter().filter(|item| item.classical.top1).count();
    let improvements = items
        .iter()
        .filter(|item| !item.classical.top1 && item.ai.top1)
        .count();
    budgets
        .iter()
        .map(|budget| {
            let count = f64::from(u32::try_from(items.len()).unwrap_or(u32::MAX));
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let allowed = (count * budget).floor() as usize;
            let calls = allowed.min(improvements);
            OraclePoint {
                call_budget: *budget,
                ai_call_count: calls,
                top1_rate: ratio(classical_correct + calls, items.len()),
            }
        })
        .collect()
}

fn ratio(numerator: usize, denominator: usize) -> f64 {
    f64::from(u32::try_from(numerator).unwrap_or(u32::MAX))
        / f64::from(u32::try_from(denominator).unwrap_or(u32::MAX))
}

fn nearest_rank(sorted: &[u64], percentile: usize) -> u64 {
    let rank = sorted.len().saturating_mul(percentile).div_ceil(100);
    sorted[rank.saturating_sub(1)]
}

fn hash_field(hasher: &mut Sha256, value: &[u8]) {
    hasher.update(u64::try_from(value.len()).unwrap_or(u64::MAX).to_be_bytes());
    hasher.update(value);
}
